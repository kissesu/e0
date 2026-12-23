// 仅做供应商协议转换。模型消息不是本机控制帧，发送许可来自数据库写者。
use super::*;
use std::process::Command;

// 受管执行。工具由官方客户端运行，系统保护包住整个进程树，工作树只用来归集代码。
#[derive(Clone, Copy)]
pub struct Native<'a> {
    pub guard: &'a guard::Guard,
    pub tree: &'a Path,
    pub resume: Option<&'a str>,
}
#[derive(Clone, Copy)]
pub enum Mode<'a> {
    Analysis,
    // 内置布局样例，唯一的写入由宿主完成。
    Layout,
    Native(Native<'a>),
}
impl<'a> Mode<'a> {
    fn native(self) -> Option<Native<'a>> {
        match self {
            Self::Native(n) => Some(n),
            _ => None,
        }
    }
    fn name(self) -> &'static str {
        match self {
            Self::Analysis => "analysis",
            Self::Layout => "managed",
            Self::Native(_) => "native",
        }
    }
    fn start(self, program: &Path) -> Command {
        self.native()
            .map_or_else(|| Command::new(program), |n| n.guard.command(program))
    }
}

pub const GUIDE: &str = "当前目录是本任务的独立工作树。先读其中的 README、AGENTS.md、CLAUDE.md 等说明并遵守。代码改动放在这里，由 e0 归集成候选。除非任务明确要求，不要切换分支、合入或推送。任务需要时可以直接使用仓库外的普通目录，无需请求许可。不得修改或删除 macOS 系统级文件和配置，这类操作会被系统保护拦下，遇到时说明具体目标和原因，不要换别的途径。需求有歧义时按任务原文选择最稳妥的做法，并在结尾说明。完成后写明改了什么、怎样验证。";

pub fn command(name: &str, model: &str, mode: Mode<'_>) -> Result<Command> {
    if name == "claude" {
        if model.starts_with('-') {
            return Err(accounts::claude::SDK.into());
        }
        let path = native(name).map_err(|_| accounts::claude::SDK)?;
        let (electron, bridge) = claude_runtime().map_err(|_| accounts::claude::RUNTIME)?;
        let mut command = mode.start(&electron);
        command.arg(bridge).arg(path).arg(model).arg(mode.name());
        return Ok(command);
    }
    if name != "codex" || model.starts_with('-') {
        return Err("无效的供应商或模型".into());
    }
    let path = native(name)?;
    let mut command = mode.start(&path);
    command.args(["app-server", "--listen", "stdio://"]);
    for feature in ["hooks", "plugins", "apps", "browser_use", "computer_use"] {
        command.args(["--disable", feature]);
    }
    if mode.native().is_none() {
        command.args(["--disable", "shell_tool"]);
    }
    Ok(command)
}

// 工具沿用用户平时的开发环境。只传普通环境变量，密钥类变量不进入模型进程。
pub fn toolchain(command: &mut Command) -> Result<()> {
    let home = env::var_os("HOME").map(PathBuf::from);
    let mut dirs: Vec<PathBuf> = env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .filter(|p| p.is_absolute())
        .collect();
    if let Some(home) = &home {
        command.env("HOME", home);
        dirs.extend([".local/bin", ".cargo/bin"].map(|d| home.join(d)));
    }
    dirs.extend(
        [
            "/opt/homebrew/bin",
            "/opt/homebrew/sbin",
            "/usr/local/bin",
            "/usr/bin",
            "/bin",
            "/usr/sbin",
            "/sbin",
        ]
        .map(PathBuf::from),
    );
    let mut seen = std::collections::HashSet::new();
    dirs.retain(|d| seen.insert(d.clone()));
    command.env("PATH", env::join_paths(dirs)?);
    for name in [
        "LANG",
        "LC_ALL",
        "LC_CTYPE",
        "TMPDIR",
        "SHELL",
        "USER",
        "LOGNAME",
        "SSH_AUTH_SOCK",
    ] {
        if let Some(value) = env::var_os(name) {
            command.env(name, value);
        }
    }
    Ok(())
}

pub fn native(name: &str) -> Result<PathBuf> {
    // Finder 启动时 PATH 通常只含系统目录。仅普通桌面实例补查原生客户端安装目录，
    // 不改子进程环境，也不让隔离测试误用真实账号。
    let preview = env::args().nth(2).as_deref() == Some("--preview");
    let installed = ["/opt/homebrew/bin", "/usr/local/bin"]
        .into_iter()
        .map(PathBuf::from)
        .chain(env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/bin")));
    let path = env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .chain(installed.filter(|_| preview && matches!(name, "codex" | "claude")))
        .filter(|p| p.is_absolute())
        .map(|p| p.join(name))
        .find(|p| {
            p.metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
        .ok_or("未安装对应的原生模型程序")?
        .canonicalize()?;
    // 测试实例允许本机协议夹具，正式窗口拒绝脚本包装器。
    if env::args().nth(2).as_deref() != Some("--isolated")
        && !(cfg!(test) && env::var("E0_TEST_PROVIDER").as_deref() == Ok(name))
    {
        let mut magic = [0_u8; 4];
        fs::File::open(&path)?.read_exact(&mut magic)?;
        if !matches!(
            u32::from_be_bytes(magic),
            0xcffaedfe | 0xfeedfacf | 0xcafebabe | 0xcafebabf | 0xbebafeca | 0xbfbafeca
        ) || path
            .file_name()
            .is_some_and(|n| n == "node" || n == "nodejs")
        {
            return Err("需要原生模型程序，拒绝脚本和 Node 包装器".into());
        }
    }
    Ok(path)
}

pub fn claude_runtime() -> Result<(PathBuf, PathBuf)> {
    let exe = env::current_exe()?;
    let bin = exe.parent().ok_or("服务路径无效")?;
    // 发布版只允许同一个应用包的桌面可执行文件。开发版只用本项目锁定的 Electron。
    let (electron, bridge) = if bin.ends_with("Resources/app/runtime/bin") {
        let contents = bin.ancestors().nth(4).ok_or("应用目录无效")?;
        let mut programs = fs::read_dir(contents.join("MacOS"))?
            .collect::<std::io::Result<Vec<_>>>()?
            .into_iter()
            .map(|e| e.path())
            .filter(|p| {
                !p.is_symlink()
                    && p.metadata()
                        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            });
        let exe = programs.next().ok_or("缺少 Electron 桌面程序")?;
        if programs.next().is_some() {
            return Err("桌面程序不唯一，未发送".into());
        }
        (
            exe.canonicalize()?,
            contents.join("Resources/app/runtime/claude.mjs"),
        )
    } else {
        let project = bin
            .ancestors()
            .find(|p| p.ends_with("target"))
            .and_then(Path::parent)
            .ok_or("缺少项目目录")?;
        (
            project.join("node_modules/electron/dist/Electron.app/Contents/MacOS/Electron"),
            project.join("dist/claude.mjs"),
        )
    };
    if !electron.is_file() || !bridge.is_file() || bridge.is_symlink() {
        return Err(accounts::claude::RUNTIME.into());
    }
    Ok((electron, bridge))
}

pub struct Request<'a> {
    pub dispatch: Option<&'a accounts::dispatch::Dispatch>,
    pub mode: Mode<'a>,
    pub model: &'a str,
    pub prompt: &'a str,
    pub dir: &'a Path,
}
pub(super) fn frame(reader: &mut impl BufRead) -> Result<V> {
    frame_within(reader, 524288)
}
// 官方工具会把命令输出和文件差异放进同一帧，上限相应放宽。
fn frame_within(reader: &mut impl BufRead, limit: u64) -> Result<V> {
    let mut line = String::new();
    let n = reader.take(limit + 1).read_line(&mut line)? as u64;
    if n == 0 || n > limit || !line.ends_with('\n') {
        return Err("模型帧不完整或超限".into());
    }
    let v: V = serde_json::from_str(&line)?;
    if !v.is_object() {
        return Err("模型帧格式错误".into());
    }
    Ok(v)
}
pub(super) fn write_frame(w: &mut impl Write, v: V) -> Result<()> {
    writeln!(w, "{v}")?;
    w.flush()?;
    Ok(())
}

const WIDE: u64 = 32 * 1024 * 1024;

// 原样交给宿主，由它先脱敏再截短。
fn text(v: &V) -> &str {
    v.as_str().unwrap_or_default()
}
// Codex 条目转成两家共用的工具记录：名称与对象。说明文字和推理不算工具。
fn codex_tool(item: &V) -> Option<(String, String)> {
    let kind = item["type"].as_str()?;
    let target = match kind {
        "userMessage" | "agentMessage" | "reasoning" | "plan" | "hookPrompt"
        | "contextCompaction" | "enteredReviewMode" | "exitedReviewMode" => return None,
        "commandExecution" => text(&item["command"]).to_owned(),
        "fileChange" => item["changes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| c["path"].as_str())
            .take(20)
            .collect::<Vec<_>>()
            .join("\n"),
        "mcpToolCall" => format!("{} · {}", text(&item["server"]), text(&item["tool"])),
        _ => text(&item["query"]).to_owned(),
    };
    Some((kind.chars().take(60).collect(), target))
}
// 累计用量包含续接前的回合，减去本轮首次上报之前的部分。
fn codex_usage(first: &V, now: &V) -> V {
    let mut out = json!({});
    for key in [
        "inputTokens",
        "outputTokens",
        "cachedInputTokens",
        "totalTokens",
    ] {
        let earlier = first["total"][key]
            .as_i64()
            .zip(first["last"][key].as_i64())
            .map_or(0, |(total, last)| (total - last).max(0));
        out[key] = json!(now["total"][key].as_i64().map(|n| n - earlier));
    }
    out
}

fn schema() -> V {
    json!({"type":"object","properties":{"lineY":{"type":"integer","enum":[90]}},"required":["lineY"],"additionalProperties":false})
}

pub fn codex(
    req: Request<'_>,
    mut reader: impl BufRead,
    mut input: impl Write,
    handoff: impl FnOnce() -> Result<()>,
    mut emit: impl FnMut(V) -> Result<()>,
) -> Result<()> {
    let mut permit = Some(handoff);
    let mut stage = 1;
    let mut thread = String::new();
    let mut turn = String::new();
    let mut answer = String::new();
    let mut usage = V::Null;
    let mut called = false;
    let native = req.mode.native();
    let managed = matches!(req.mode, Mode::Layout);
    let mut first = V::Null;
    let mut open = std::collections::HashSet::new();
    write_frame(
        &mut input,
        json!({"id":1,"method":"initialize","params":{
        "capabilities":{"experimentalApi":managed || native.is_some()},"clientInfo":{"name":"e0_preview","title":"e0","version":"2.0.0"}}}),
    )?;
    loop {
        let limit = if native.is_some() { WIDE } else { 524288 };
        let m = if stage == 2 && req.dispatch.is_some() {
            accounts::response(|| frame_within(&mut reader, limit))?
        } else {
            frame_within(&mut reader, limit)?
        };
        let (p, r) = (&m["params"], &m["result"]);
        if !m["error"].is_null() {
            if native.is_some() {
                return Err(format!("Codex 请求失败 · {}", text(&m["error"]["message"])).into());
            }
            return Err("模型请求失败".into());
        }
        let method = m["method"].as_str().unwrap_or_default();
        if !method.is_empty() && m.get("id").is_some() {
            if native.is_some() {
                // 已声明不逐项询问。仍收到命令或改文件的询问时直接放行，边界由系统保护负责。
                // 其他请求需要 Codex 自己的界面，如实登记为平台限制。
                let reply = if matches!(
                    method,
                    "item/commandExecution/requestApproval" | "item/fileChange/requestApproval"
                ) && !turn.is_empty()
                    && p["threadId"] == thread
                    && p["turnId"] == turn
                {
                    json!({"id":m["id"],"result":{"decision":"accept"}})
                } else {
                    if !turn.is_empty() {
                        emit(json!({"kind":"limit","source":"Codex",
                            "text":format!("{method} 需要 Codex 自己的界面处理，本轮未应答")}))?;
                    }
                    json!({"id":m["id"],"error":{"code":-32601,"message":"e0 不支持该请求"}})
                };
                write_frame(&mut input, reply)?;
                continue;
            }
            if managed {
                if method != "item/tool/call"
                    || turn.is_empty()
                    || p["threadId"] != thread
                    || p["turnId"] != turn
                    || called
                    || !answer.is_empty()
                    || !(m["id"].is_i64() || m["id"].as_str().is_some_and(|s| !s.is_empty()))
                {
                    return Err("未授权或错序的工具调用".into());
                }
                let result = emit(
                    json!({"kind":"invoke","call":p["callId"],"tool":p["tool"],"args":p["arguments"]}),
                );
                let ok = result.is_ok();
                write_frame(
                    &mut input,
                    json!({"id":m["id"],"result":{"success":ok,"contentItems":[{"type":"inputText","text":if ok{"已由宿主核验写入"}else{"工具失败，停止"}}]}}),
                )?;
                result?;
                called = true;
                continue;
            }
            write_frame(
                &mut input,
                json!({"id":m["id"],"error":{"code":-32601,"message":"文字分析未授权工具"}}),
            )?;
            continue;
        }
        if let Some(id) = m.get("id") {
            if id.as_u64() != Some(stage) || !r.is_object() {
                return Err("响应顺序错误".into());
            }
            match stage {
                1 => {
                    if req.dispatch.is_some() {
                        accounts::check_init(r).map_err(|_| accounts::dispatch::LOGIN)?;
                    } else if !cfg!(test) {
                        return Err(accounts::dispatch::LOGIN.into());
                    }
                    write_frame(&mut input, json!({"method":"initialized","params":{}}))?;
                    let mut start = json!({"id":2,"method":"thread/start","params":{
                        "model":req.model,"cwd":req.dir,"ephemeral":true,"approvalPolicy":"never","sandbox":"read-only",
                        "config":{"web_search":"disabled","features":{"shell_tool":false,"hooks":false,"plugins":false,"apps":false,"browser_use":false,"computer_use":false}},
                        "developerInstructions":"只回答本轮问题，不运行工具。"}});
                    if req.dispatch.is_some_and(|d| d.cli()) {
                        // CLI 登录沿用官方凭据，线程不加载用户配置中的外部工具和项目指令。
                        write_frame(
                            &mut input,
                            json!({"id":4,"method":"config/read","params":{"cwd":req.dir,"includeLayers":false}}),
                        )?;
                        let config = accounts::response(|| frame(&mut reader))?;
                        let effective = &config["result"]["config"];
                        if config["id"] != 4
                            || !effective.is_object()
                            || effective["model_provider"] != "openai"
                            || !effective["openai_base_url"].is_null()
                            || !matches!(
                                effective["chatgpt_base_url"].as_str(),
                                None | Some(
                                    "https://chatgpt.com/backend-api"
                                        | "https://chatgpt.com/backend-api/"
                                )
                            )
                            || !effective["model_instructions_file"].is_null()
                        {
                            return Err(accounts::dispatch::PROVIDER.into());
                        }
                        let mut disabled = json!({});
                        if !effective["mcp_servers"].is_null() {
                            for name in effective["mcp_servers"]
                                .as_object()
                                .ok_or(accounts::dispatch::PROVIDER)?
                                .keys()
                            {
                                disabled[name] = json!({"enabled":false});
                            }
                        }
                        let overrides = &mut start["params"]["config"];
                        overrides["mcp_servers"] = disabled;
                        overrides["project_doc_max_bytes"] = json!(0);
                        for feature in [
                            "memories",
                            "multi_agent",
                            "multi_agent_v2",
                            "image_generation",
                            "code_mode",
                            "standalone_web_search",
                        ] {
                            overrides["features"][feature] = json!(false);
                        }
                    }
                    if let Some(n) = native {
                        // 首次和续接共用同一组参数。Codex 自带沙箱会按目录限制写入，
                        // 因此关闭，由外层系统保护统一负责。只影响本线程，不改用户配置。
                        let params = &mut start["params"];
                        params["cwd"] = json!(n.tree);
                        params["sandbox"] = json!("danger-full-access");
                        params["developerInstructions"] = json!(GUIDE);
                        params["config"]["web_search"] = json!("live");
                        params["config"]["features"]["shell_tool"] = json!(true);
                        if let Some(id) = n.resume {
                            let fields = params.as_object_mut().ok_or("线程参数无效")?;
                            fields.remove("ephemeral");
                            fields.insert("threadId".into(), json!(id));
                            fields.insert("excludeTurns".into(), json!(true));
                            start["method"] = json!("thread/resume");
                        } else {
                            params["ephemeral"] = json!(false);
                        }
                    } else if managed {
                        start["params"]["dynamicTools"] = json!([{"name":"layout","description":"修改样例连线","inputSchema":schema()}]);
                        start["params"]["developerInstructions"] =
                            json!("仅调用一次 layout 修改样例连线，成功后给出终稿。");
                    }
                    write_frame(&mut input, start)?;
                }
                2 => {
                    if r["modelProvider"] != "openai"
                        || r["thread"]
                            .get("modelProvider")
                            .is_some_and(|v| v != "openai")
                    {
                        return Err(accounts::dispatch::PROVIDER.into());
                    }
                    if r["model"] != req.model {
                        return Err("线程模型不一致".into());
                    }
                    thread = field(&r["thread"], "id", 200)?.to_owned();
                    if let Some(n) = native {
                        if n.resume.is_some_and(|id| id != thread) {
                            return Err("Codex 续接到了其他线程".into());
                        }
                        if r["approvalPolicy"] != "never"
                            || r["sandbox"]["type"] != "dangerFullAccess"
                        {
                            return Err(LIMITED.into());
                        }
                    }
                    let verified = if let Some(d) = req.dispatch {
                        let deadline = d.verify(&mut reader, &mut input, &thread)?;
                        d.current(deadline)?;
                        Some((d, deadline))
                    } else {
                        None
                    };
                    permit.take().ok_or("未取得发送许可")?()?;
                    if let Some((d, deadline)) = verified {
                        d.current(deadline)?;
                    }
                    let mut start = json!({"id":3,"method":"turn/start","params":{
                        "threadId":thread,"input":[{"type":"text","text":req.prompt,"text_elements":[]}],
                        "model":req.model,"approvalPolicy":"never","sandboxPolicy":{"type":"readOnly","networkAccess":false}}});
                    if let Some(n) = native {
                        start["params"]["cwd"] = json!(n.tree);
                        start["params"]["sandboxPolicy"] = json!({"type":"dangerFullAccess"});
                    }
                    write_frame(&mut input, start)?;
                }
                3 => {
                    turn = field(&r["turn"], "id", 200)?.to_owned();
                    let mut e = json!({"kind":"accepted","model":req.model,"turn":turn});
                    if native.is_some() {
                        e["thread"] = json!(thread);
                    }
                    emit(e)?;
                }
                _ => return Err("未请求的响应".into()),
            }
            stage += 1;
            continue;
        }
        if managed
            && matches!(
                method,
                "turn/completed"
                    | "item/completed"
                    | "item/agentMessage/delta"
                    | "error"
                    | "model/rerouted"
            )
            && (turn.is_empty()
                || p["threadId"] != thread
                || if method == "turn/completed" {
                    p["turn"]["id"] != turn
                } else {
                    p["turnId"] != turn
                })
        {
            return Err("受管线程或回合错序".into());
        }
        if thread.is_empty() || p["threadId"] != thread {
            continue;
        }
        if method == "model/rerouted" {
            return Err("本轮发生模型切换".into());
        }
        if turn.is_empty() {
            continue;
        }
        if method == "thread/tokenUsage/updated" && p["turnId"] == turn {
            let u = &p["tokenUsage"]["total"];
            if native.is_some() && settings::normalize("codex", u).4.is_some() {
                if first.is_null() {
                    first = p["tokenUsage"].clone();
                }
                usage = codex_usage(&first, &p["tokenUsage"]);
            } else if settings::normalize("codex", u).4.is_some() {
                usage = json!({"inputTokens":u["inputTokens"].as_i64(),"outputTokens":u["outputTokens"].as_i64(),"cachedInputTokens":u["cachedInputTokens"].as_i64(),"totalTokens":u["totalTokens"].as_i64()});
            }
        }
        if method == "turn/completed" && p["turn"]["id"] == turn {
            if p["turn"]["status"] != "completed" || answer.trim().is_empty() {
                let reason = text(&p["turn"]["error"]["message"]);
                if native.is_some() && !reason.is_empty() {
                    return Err(format!("Codex 回合未完成 · {reason}").into());
                }
                return Err("终稿不完整".into());
            }
            return emit(json!({"kind":"final","text":answer,"usage":usage}));
        }
        if p["turnId"] != turn {
            continue;
        }
        match method {
            "item/agentMessage/delta" if p["delta"].is_string() => {
                emit(json!({"kind":"delta","text":p["delta"]}))?
            }
            "item/completed"
                if p["item"]["type"] == "agentMessage" && p["item"]["phase"] != "commentary" =>
            {
                if managed && (!called || !answer.is_empty()) {
                    return Err("终稿顺序错误".into());
                }
                answer = field(&p["item"], "text", 120000)?.to_owned();
                if native.is_some() {
                    emit(json!({"kind":"delta","text":"\n"}))?;
                }
            }
            // Codex 自行重试的断线不算失败，工具和回合继续。
            "error" if native.is_some() && p["willRetry"] == true => {}
            "error" if native.is_some() => {
                return Err(format!("Codex 回合失败 · {}", text(&p["error"]["message"])).into());
            }
            "error" => return Err("模型回合失败".into()),
            "item/started" | "item/completed" if native.is_some() => {
                let item = &p["item"];
                let Some((tool, target)) = codex_tool(item) else {
                    continue;
                };
                let call = field(item, "id", 128)?;
                if open.insert(call.to_owned()) {
                    emit(
                        json!({"kind":"tool","call":call,"tool":tool,"target":target,"state":"started"}),
                    )?;
                }
                if method == "item/completed" {
                    let state = match item["status"].as_str() {
                        Some("failed") => "failed",
                        Some("declined") => "denied",
                        _ if item["exitCode"].as_i64().is_some_and(|c| c != 0) => "failed",
                        _ => "completed",
                    };
                    if state == "denied" {
                        emit(json!({"kind":"limit","source":"Codex","call":call,
                            "text":format!("Codex 自行拒绝了 {tool} · {target}")}))?;
                    }
                    let output = item["aggregatedOutput"]
                        .as_str()
                        .or(item["error"]["message"].as_str());
                    emit(
                        json!({"kind":"tool","call":call,"tool":tool,"state":state,"output":output,"exit":item["exitCode"]}),
                    )?;
                }
            }
            "item/commandExecution/outputDelta" | "item/fileChange/outputDelta"
                if native.is_some()
                    && p["delta"].is_string()
                    && p["itemId"].as_str().is_some_and(|c| open.contains(c)) =>
            {
                emit(json!({"kind":"output","call":p["itemId"],"text":p["delta"]}))?
            }
            _ => {}
        }
    }
}

pub const LIMITED: &str = "Codex 自身的受管配置不允许本次执行所需的权限，未发送。限制来自 Codex 或所在组织的 requirements 配置，不是 e0。调整该配置后可在原任务重试";

// SDK 子进程只转换消息。授权与写入由宿主负责，工具成功回执须等实际写入。
pub fn claude(
    req: Request<'_>,
    mut reader: impl BufRead,
    mut input: impl Write,
    handoff: impl FnOnce() -> Result<()>,
    mut emit: impl FnMut(V) -> Result<()>,
) -> Result<()> {
    let ready = frame(&mut reader).map_err(|_| accounts::claude::SDK)?;
    let check = || -> Result<()> {
        if let Some(dispatch) = req.dispatch {
            dispatch.check_claude(req.model, &ready)
        } else if ready == json!({"kind":"ready"}) {
            Ok(())
        } else {
            Err(accounts::claude::SDK.into())
        }
    };
    check()?;
    handoff()?;
    check()?;
    write_frame(&mut input, json!({"prompt":req.prompt}))?;
    let init = frame(&mut reader)?;
    if init["kind"] != "accepted" || init["model"] != req.model {
        return Err("Claude 模型凭据不符".into());
    }
    let turn = field(&init, "turn", 200)?;
    let mut e = json!({"kind":"accepted","turn":turn,"model":req.model});
    if let Some(n) = req.mode.native() {
        // Claude 的会话号同时用于续接。
        if n.resume.is_some_and(|id| id != turn) {
            return Err("Claude 续接到了其他会话".into());
        }
        e["thread"] = json!(turn);
    }
    emit(e)?;
    let mut written = false;
    let mut proof = false;
    let native = req.mode.native();
    let managed = matches!(req.mode, Mode::Layout);
    loop {
        let msg = frame_within(&mut reader, if native.is_some() { WIDE } else { 524288 })?;
        if native.is_some() && msg["kind"] == "invalid" {
            return Err("Claude 会话中断或回执不完整".into());
        }
        if msg["turn"] != turn {
            return Err("Claude 会话不一致".into());
        }
        if matches!(msg["kind"].as_str(), Some("invoke" | "final"))
            && let Some(dispatch) = req.dispatch
        {
            dispatch.check_claude_receipt()?;
        }
        match msg["kind"].as_str() {
            Some("delta") if msg["text"].is_string() => {
                emit(json!({"kind":"delta","text":msg["text"]}))?
            }
            // 官方工具由 SDK 上报，字段与 Codex 的转换结果一致。
            Some("tool" | "limit") if native.is_some() => {
                let mut e = msg.clone();
                if e["kind"] == "limit" {
                    e["source"] = json!("Claude");
                } else if field(&e, "call", 128)? != e["call"]
                    || field(&e, "tool", 128)? != e["tool"]
                {
                    return Err("工具调用标识无效".into());
                }
                e.as_object_mut().ok_or("工具记录无效")?.remove("turn");
                emit(e)?
            }
            Some("failed") if native.is_some() => {
                return Err(format!("Claude 回合未完成 · {}", text(&msg["text"])).into());
            }
            Some("invoke")
                if managed
                    && !written
                    && msg["tool"] == "layout"
                    && msg["args"] == json!({"lineY":90}) =>
            {
                let call = field(&msg, "call", 128)?;
                if msg["call"] != call {
                    return Err("工具调用标识无效".into());
                }
                emit(json!({"kind":"invoke","call":call,"tool":msg["tool"],"args":msg["args"]}))?;
                write_frame(&mut input, json!({"ok":true,"call":call}))?;
                written = true;
                proof = false;
            }
            Some("proof") if msg["model"] == req.model => proof = true,
            Some("final") if proof && (!managed || written) => {
                return emit(
                    json!({"kind":"final","text":field(&msg,"text",120000)?,"usage":msg["usage"]}),
                );
            }
            _ => return Err("Claude SDK 回执缺失、错序或工具未授权".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> Request<'static> {
        Request {
            dispatch: None,
            mode: Mode::Analysis,
            model: "fixture",
            prompt: "禁止泄露的正文",
            dir: Path::new("/"),
        }
    }
    #[test]
    fn no_prompt_before_permission() {
        let conversation=b"{\"id\":1,\"result\":{}}\n{\"id\":2,\"result\":{\"modelProvider\":\"openai\",\"thread\":{\"id\":\"t\"},\"model\":\"fixture\"}}\n";
        for name in ["codex", "claude"] {
            let mut output = Vec::new();
            let mut calls = 0;
            let deny = || -> Result<()> {
                calls += 1;
                Err("已撤权".into())
            };
            let emit = |_| -> Result<()> { panic!("不应交付") };
            let result = if name == "codex" {
                codex(request(), &conversation[..], &mut output, deny, emit)
            } else {
                claude(
                    request(),
                    &b"{\"kind\":\"ready\"}\n"[..],
                    &mut output,
                    deny,
                    emit,
                )
            };
            assert_eq!(result.unwrap_err().to_string(), "已撤权");
            assert_eq!(calls, 1);
            assert!(
                !String::from_utf8(output)
                    .unwrap()
                    .contains(request().prompt)
            );
        }
    }
    #[test]
    fn malformed_and_oversized_frames_fail_closed() {
        for bytes in [
            b"{}".to_vec(),
            b"[]\n".to_vec(),
            b"garbage\n".to_vec(),
            vec![b'a'; 524289],
        ] {
            assert!(frame(&mut bytes.as_slice()).is_err());
        }
    }
    #[test]
    fn rejects_replayed_and_foreign_frames() {
        let frames = b"{\"id\":1,\"result\":{}}\n{\"id\":1,\"result\":{}}\n";
        assert!(
            codex(
                request(),
                &frames[..],
                Vec::new(),
                || panic!("不应发送"),
                |_| panic!("不应交付")
            )
            .is_err()
        );
        let frames = b"{\"kind\":\"handoff\"}\n{\"kind\":\"final\"}\n";
        assert!(
            claude(
                request(),
                &frames[..],
                Vec::new(),
                || Ok(()),
                |_| panic!("伪造控制帧")
            )
            .is_err()
        );
    }
    #[test]
    fn codex_analysis_rejects_dynamic_tool() {
        let frames = [
            json!({"id":1,"result":{}}),
            json!({"id":2,"result":{"modelProvider":"openai","thread":{"id":"t"},"model":"fixture"}}),
            json!({"id":3,"result":{"turn":{"id":"r"}}}),
            json!({"id":7,"method":"item/tool/call","params":{"threadId":"t","turnId":"r","tool":"layout","callId":"c","arguments":{"lineY":90}}}),
        ].iter().map(|v|format!("{v}\n")).collect::<String>();
        let mut out = Vec::new();
        assert!(
            codex(
                request(),
                frames.as_bytes(),
                &mut out,
                || Ok(()),
                |e| {
                    assert_eq!(e["kind"], "accepted");
                    Ok(())
                }
            )
            .is_err()
        );
        let output = String::from_utf8(out).unwrap();
        assert!(!output.contains("dynamicTools"));
        let reply: V = serde_json::from_str(output.lines().last().unwrap()).unwrap();
        assert_eq!(reply["id"], 7);
        assert_eq!(reply["error"]["code"], -32601);
    }

    #[test]
    fn claude_tool_is_single_use_and_requires_host_ack() {
        for case in [
            "正常",
            "撤权",
            "越界",
            "重复",
            "错序",
            "错回合",
            "只读",
            "无后续证据",
        ] {
            let mut req = request();
            if case != "只读" {
                req.mode = Mode::Layout;
            }
            let init = json!({"kind":"accepted","model":"fixture","turn":"t"});
            let invoke = json!({"kind":"invoke","turn":if case=="错回合"{"x"}else{"t"},"tool":"layout","call":"c","args":{"lineY":if case=="越界"{91}else{90}}});
            let proof = json!({"kind":"proof","model":"fixture","turn":"t"});
            let mut rows = vec![json!({"kind":"ready"}), init];
            if case == "错序" {
                rows.swap(0, 1);
            }
            if case == "无后续证据" {
                rows.push(proof.clone());
            }
            rows.push(invoke.clone());
            if case == "重复" {
                rows.push(invoke);
            }
            if case != "无后续证据" {
                rows.push(proof);
            }
            rows.push(json!({"kind":"final","turn":"t","text":"完成"}));
            let input = rows.iter().map(|e| format!("{e}\n")).collect::<String>();
            let mut out = Vec::new();
            let mut calls = 0;
            let mut delivered = false;
            let result = claude(
                req,
                input.as_bytes(),
                &mut out,
                || Ok(()),
                |e| {
                    if e["kind"] == "invoke" {
                        calls += 1;
                        if case == "撤权" {
                            return Err("已撤权".into());
                        }
                    }
                    delivered |= e["kind"] == "final";
                    Ok(())
                },
            );
            assert_eq!(result.is_ok(), case == "正常", "{case}");
            assert_eq!(delivered, case == "正常");
            assert_eq!(
                calls,
                usize::from(matches!(case, "正常" | "撤权" | "重复" | "无后续证据"))
            );
            assert_eq!(
                String::from_utf8(out)
                    .unwrap()
                    .lines()
                    .filter(|l| serde_json::from_str::<V>(l).unwrap()["ok"] == true)
                    .count(),
                usize::from(matches!(case, "正常" | "重复" | "无后续证据"))
            );
        }
    }
}
