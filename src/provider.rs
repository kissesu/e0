// 仅做供应商协议转换。模型消息不是本机控制帧，发送许可来自数据库写者。
use super::*;
use std::process::Command;
pub mod discussion;

// 受管执行。工具由官方客户端运行，系统保护包住整个进程树，工作树只用来归集代码。
#[derive(Clone, Copy)]
pub struct Native<'a> {
    pub guard: &'a guard::Guard,
    pub tree: &'a Path,
    pub resume: Option<&'a str>,
    pub prior: Prior<'a>,
}
// 续接时据此与供应商对账。
#[derive(Clone, Copy, Default)]
pub struct Prior<'a> {
    // 本会话最近一次有接收回执的回合。
    pub turn: Option<&'a str>,
    // 上一轮发出后没有等到接收回执，回合号未知。
    pub lost: bool,
}
#[derive(Clone, Copy)]
pub enum Mode<'a> {
    Analysis,
    Native(Native<'a>),
}
impl<'a> Mode<'a> {
    fn native(self) -> Option<Native<'a>> {
        match self {
            Self::Native(n) => Some(n),
            Self::Analysis => None,
        }
    }
    fn name(self) -> &'static str {
        match self {
            Self::Analysis => "analysis",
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
const PARTIAL: &str = "模型帧不完整或超限";
// 通道断开：对方退出、只写了半帧，或已不再读取。本人停止等由宿主给出的原因不算。
pub(super) fn broken(e: &(dyn std::error::Error + 'static)) -> bool {
    use std::io::ErrorKind::{BrokenPipe, ConnectionReset, UnexpectedEof};
    e.downcast_ref::<std::io::Error>()
        .map_or(e.to_string() == PARTIAL, |e| {
            matches!(e.kind(), BrokenPipe | ConnectionReset | UnexpectedEof)
        })
}
// 官方工具会把命令输出和文件差异放进同一帧，上限相应放宽。
fn frame_within(reader: &mut impl BufRead, limit: u64) -> Result<V> {
    let mut line = String::new();
    let n = reader.take(limit + 1).read_line(&mut line)? as u64;
    if n == 0 || n > limit || !line.ends_with('\n') {
        return Err(PARTIAL.into());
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

// 用户规则可以把命令标为需询问，Codex 自己也会挑出部分命令来询问。never 会直接拒绝它们，
// on-request 改为询问客户端，由 e0 一律立即放行，不经过本人。
const POLICY: &str = "on-request";

// 本次执行期间报告过的额度。执行不限时长，可能跨过窗口重置，用尽与否要按当前时间判断。
#[derive(Default)]
struct Quota {
    reached: bool,
    // 是否已满和恢复时间（毫秒），依次为主、次窗口。
    windows: [Option<(bool, Option<i64>)>; 2],
}
impl Quota {
    // 更新可能只含部分字段，缺少的沿用上次读数。
    fn update(&mut self, limits: &V, now: i64) {
        if !limits["limitId"].is_null() && limits["limitId"] != "codex" {
            return;
        }
        let mut told = false;
        for (slot, key) in self.windows.iter_mut().zip(["primary", "secondary"]) {
            let w = &limits[key];
            let Some(used) = w["usedPercent"].as_f64() else {
                continue;
            };
            told = true;
            let reset = w["resetsAt"].as_i64().and_then(|n| n.checked_mul(1000));
            let earlier = slot.and_then(|(_, reset)| reset).filter(|n| *n > now);
            *slot = Some((used >= 100., reset.or(earlier)));
        }
        if !limits["rateLimitReachedType"].is_null() {
            self.reached = true;
        } else if told && !self.windows.iter().flatten().any(|w| w.0) {
            self.reached = false;
        }
    }
    // 当前仍用尽时返回恢复时间。到了恢复时间就不再算，新的额度通知可能晚于新的用量。
    fn spent(&self, now: i64) -> Option<Option<i64>> {
        let full: Vec<_> = self.windows.iter().flatten().filter(|w| w.0).collect();
        if full.is_empty() {
            return self.reached.then_some(None);
        }
        let mut left = full
            .iter()
            .filter(|w| w.1.is_none_or(|reset| reset > now))
            .peekable();
        left.peek()?;
        Some(left.filter_map(|w| w.1).max())
    }
}
// 只按 Codex 给出的错误类别归因，不从说明文字推断。
fn codex_fault(error: &V, spent: Option<Option<i64>>) -> String {
    use accounts::dispatch::{CUT, RELOGIN};
    let info = &error["codexErrorInfo"];
    let (name, status) = match info.as_object().and_then(|o| o.iter().next()) {
        Some((name, detail)) => (name.as_str(), detail["httpStatusCode"].as_i64()),
        None => (text(info), None),
    };
    let why = text(&error["message"]);
    let known = match (name, status) {
        ("unauthorized", _) | (_, Some(401)) => RELOGIN.to_owned(),
        ("usageLimitExceeded", _) | (_, Some(429)) => {
            accounts::dispatch::spent(spent.unwrap_or_default())
        }
        (
            "httpConnectionFailed"
            | "responseStreamConnectionFailed"
            | "responseStreamDisconnected"
            | "responseTooManyFailedAttempts",
            _,
        ) => CUT.to_owned(),
        _ => "Codex 回合未完成".to_owned(),
    };
    if why.is_empty() {
        known
    } else {
        format!("{known} · {why}")
    }
}
// 等待发送正文之前的一次答复。通知不影响结果，仓库或用户配置有问题时 Codex 会先发出警告。
fn codex_reply(reader: &mut impl BufRead, input: &mut impl Write) -> Result<V> {
    loop {
        let m = frame_within(reader, WIDE)?;
        if !m["method"].is_string() {
            return Ok(m);
        }
        if m.get("id").is_some() {
            write_frame(
                input,
                json!({"id":m["id"],"error":{"code":-32601,"message":"e0 不支持该请求"}}),
            )?;
        }
    }
}
// 核对用户配置中的供应商，返回要在线程中停用的外部工具。只读取，不修改。
fn codex_config(reader: &mut impl BufRead, input: &mut impl Write, place: &Path) -> Result<V> {
    use accounts::dispatch::PROVIDER;
    write_frame(
        input,
        json!({"id":4,"method":"config/read","params":{"cwd":place,"includeLayers":false}}),
    )?;
    let config = codex_reply(reader, input)?;
    let effective = &config["result"]["config"];
    if config["id"] != 4
        || !effective.is_object()
        || effective["model_provider"] != "openai"
        || !effective["openai_base_url"].is_null()
        || !matches!(
            effective["chatgpt_base_url"].as_str(),
            None | Some("https://chatgpt.com/backend-api" | "https://chatgpt.com/backend-api/")
        )
        || !effective["model_instructions_file"].is_null()
    {
        return Err(PROVIDER.into());
    }
    let mut disabled = json!({});
    if !effective["mcp_servers"].is_null() {
        for name in effective["mcp_servers"].as_object().ok_or(PROVIDER)?.keys() {
            disabled[name] = json!({"enabled":false});
        }
    }
    Ok(disabled)
}
// 续接后先读原会话的记录，再发送。只读取，不联系模型。
fn codex_reconcile(
    reader: &mut impl BufRead,
    input: &mut impl Write,
    thread: &str,
    prior: Prior<'_>,
) -> Result<String> {
    write_frame(
        input,
        json!({"id":5,"method":"thread/read","params":{"threadId":thread,"includeTurns":true}}),
    )?;
    // 续接时会先补发原会话的状态和用量。
    let m = codex_reply(reader, input)?;
    if m["id"] != 5 {
        return Err("响应顺序错误".into());
    }
    let Some(turns) = m["result"]["thread"]["turns"].as_array() else {
        let why = text(&m["error"]["message"]);
        return Ok(format!(
            "Codex 没有返回原会话的记录，以工作树现状为准 · {why}"
        ));
    };
    let known = |t: &&V| prior.turn.is_some_and(|id| t["id"] == id);
    let last = if prior.lost {
        turns.last().filter(|t| !known(t))
    } else {
        turns.iter().rev().find(known)
    };
    Ok(match last.map(|t| text(&t["status"])) {
        Some("completed") => "Codex 记录上一轮已完成，已续接原会话".into(),
        Some(status) => format!("Codex 记录上一轮没有完成（{status}），已续接原会话"),
        None if prior.lost => "Codex 没有收到上一轮，已续接原会话".into(),
        None => "Codex 的记录中没有找到上一轮，已续接原会话".into(),
    })
}

// 一轮的进度。中断后据此说明原因，并登记已经耗用的部分。
#[derive(Default)]
struct Round {
    stage: u64,
    usage: V,
}
pub fn codex(
    req: Request<'_>,
    reader: impl BufRead,
    input: impl Write,
    handoff: impl FnOnce() -> Result<()>,
    mut emit: impl FnMut(V) -> Result<()>,
) -> Result<()> {
    use accounts::dispatch::{CUT, LOST, UNSTARTED};
    let native = req.mode.native().is_some();
    let mut round = Round::default();
    let result = codex_round(req, reader, input, handoff, &mut emit, &mut round);
    if !native {
        return result;
    }
    result.map_err(|e| {
        // 没有完成的回合同样耗用额度。本人已停止时不再登记。
        if !round.usage.is_null() {
            let _ = emit(json!({"kind":"usage","usage":round.usage}));
        }
        if !broken(e.as_ref()) {
            return e;
        }
        match round.stage {
            1 | 2 => UNSTARTED.into(),
            3 => LOST.into(),
            _ => CUT.into(),
        }
    })
}
fn codex_round(
    req: Request<'_>,
    mut reader: impl BufRead,
    mut input: impl Write,
    handoff: impl FnOnce() -> Result<()>,
    mut emit: impl FnMut(V) -> Result<()>,
    round: &mut Round,
) -> Result<()> {
    let Round { stage, usage } = round;
    *stage = 1;
    let mut permit = Some(handoff);
    let mut thread = String::new();
    let mut turn = String::new();
    let mut answer = String::new();
    let native = req.mode.native();
    // 续接失败时改用的新会话，以及对账结果。
    let mut fresh = None;
    let mut note = None;
    let mut quota = Quota::default();
    let mut first = V::Null;
    let mut open = std::collections::HashSet::new();
    write_frame(
        &mut input,
        json!({"id":1,"method":"initialize","params":{
        "capabilities":{"experimentalApi":native.is_some()},"clientInfo":{"name":"e0_preview","title":"e0","version":"2.0.0"}}}),
    )?;
    loop {
        let limit = if native.is_some() { WIDE } else { 524288 };
        let m = if *stage == 2 && req.dispatch.is_some() {
            accounts::response(|| frame_within(&mut reader, limit))?
        } else {
            frame_within(&mut reader, limit)?
        };
        let (p, r) = (&m["params"], &m["result"]);
        if !m["error"].is_null() {
            // 原会话已经打不开。旧进程都已退出，工作树仍在，换一个新会话继续，参数完全相同。
            if *stage == 2
                && m["id"] == 2
                && let Some(start) = fresh.take()
            {
                note = Some(format!(
                    "Codex 无法打开原会话，已在原工作树新开会话 · {}",
                    text(&m["error"]["message"])
                ));
                write_frame(&mut input, start)?;
                continue;
            }
            if native.is_some() {
                return Err(format!("Codex 请求失败 · {}", text(&m["error"]["message"])).into());
            }
            return Err("模型请求失败".into());
        }
        let method = m["method"].as_str().unwrap_or_default();
        if !method.is_empty() && m.get("id").is_some() {
            if native.is_some() {
                // 命令或改文件的询问一律立即放行，不判断内容，边界由系统保护负责。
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
            write_frame(
                &mut input,
                json!({"id":m["id"],"error":{"code":-32601,"message":"文字分析未授权工具"}}),
            )?;
            continue;
        }
        if let Some(id) = m.get("id") {
            if id.as_u64() != Some(*stage) || !r.is_object() {
                return Err("响应顺序错误".into());
            }
            match *stage {
                1 => {
                    if req.dispatch.is_some() {
                        let login = req
                            .dispatch
                            .map_or(accounts::dispatch::LOGIN, |d| d.login());
                        accounts::check_init(r).map_err(|_| login)?;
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
                        // 执行时按工作树读取，受信任仓库自带的外部工具也会列出并停用。
                        let place = native.map_or(req.dir, |n| n.tree);
                        let disabled = codex_config(&mut reader, &mut input, place)?;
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
                        // 工作目录取自进程目录，不在这里写明，见 analysis::spawn。
                        params.as_object_mut().ok_or("线程参数无效")?.remove("cwd");
                        params["sandbox"] = json!("danger-full-access");
                        params["approvalPolicy"] = json!(POLICY);
                        params["approvalsReviewer"] = json!("user");
                        params["developerInstructions"] = json!(GUIDE);
                        params["config"]["web_search"] = json!("live");
                        params["config"]["features"]["shell_tool"] = json!(true);
                        params["config"]["features"]["request_permissions_tool"] = json!(false);
                        // 命令使用 e0 传入的环境，不受用户配置中的筛选影响。
                        params["config"]["shell_environment_policy"] =
                            json!({"inherit":"all","exclude":[],"include_only":[]});
                        if let Some(id) = n.resume {
                            let mut other = start.clone();
                            other["params"]["ephemeral"] = json!(false);
                            fresh = Some(other);
                            let params = &mut start["params"];
                            let fields = params.as_object_mut().ok_or("线程参数无效")?;
                            fields.remove("ephemeral");
                            fields.insert("threadId".into(), json!(id));
                            fields.insert("excludeTurns".into(), json!(true));
                            start["method"] = json!("thread/resume");
                        } else {
                            params["ephemeral"] = json!(false);
                        }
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
                        let resumed = fresh.take().is_some();
                        if resumed && n.resume != Some(&thread) {
                            return Err("Codex 续接到了其他线程".into());
                        }
                        if r["cwd"]
                            .as_str()
                            .is_some_and(|dir| Path::new(dir) != n.tree)
                        {
                            return Err("Codex 没有在本任务的工作树中打开会话".into());
                        }
                        if r["approvalPolicy"] != POLICY
                            || r["sandbox"]["type"] != "dangerFullAccess"
                        {
                            return Err(LIMITED.into());
                        }
                        if resumed {
                            note =
                                Some(codex_reconcile(&mut reader, &mut input, &thread, n.prior)?);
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
                    if let Some((d, mut deadline)) = verified {
                        // 许可前要核对仓库现场，耗时可能超过读数时限。过期就完整重新核对一次，不沿用旧读数。
                        if now() >= deadline {
                            deadline = d.verify(&mut reader, &mut input, &thread)?;
                        }
                        d.current(deadline)?;
                    }
                    let mut start = json!({"id":3,"method":"turn/start","params":{
                        "threadId":thread,"input":[{"type":"text","text":req.prompt,"text_elements":[]}],
                        "model":req.model,"approvalPolicy":"never","sandboxPolicy":{"type":"readOnly","networkAccess":false}}});
                    if let Some(n) = native {
                        start["params"]["cwd"] = json!(n.tree);
                        start["params"]["approvalPolicy"] = json!(POLICY);
                        start["params"]["sandboxPolicy"] = json!({"type":"dangerFullAccess"});
                        // 先交出会话号。发出后收不到回执时，凭它回到同一会话对账。
                        emit(json!({"kind":"thread","thread":thread}))?;
                        *stage = 3;
                    }
                    write_frame(&mut input, start)?;
                    *stage = 3;
                    continue;
                }
                3 => {
                    turn = field(&r["turn"], "id", 200)?.to_owned();
                    let mut e = json!({"kind":"accepted","model":req.model,"turn":turn});
                    if native.is_some() {
                        // 线程启动回执中的模型已核对，由 Codex 报告。
                        e["thread"] = json!(thread);
                        e["actual"] = json!(req.model);
                    }
                    emit(e)?;
                    if let Some(note) = note.take() {
                        emit(json!({"kind":"reconciled","text":note}))?;
                    }
                }
                _ => return Err("未请求的响应".into()),
            }
            *stage += 1;
            continue;
        }
        // 账号和额度的通知不属于某个线程。
        if native.is_some() && method == "account/updated" {
            let mode = p.get("authMode");
            if mode.is_some_and(|m| m.is_null() || m == "apikey") {
                return Err(accounts::dispatch::RELOGIN.into());
            }
        }
        if native.is_some() && method == "account/rateLimits/updated" {
            quota.update(&p["rateLimits"], now());
        }
        if thread.is_empty() || p["threadId"] != thread {
            continue;
        }
        if method == "model/rerouted" {
            let actual = text(&p["toModel"]);
            if native.is_some() && !turn.is_empty() && !actual.is_empty() {
                emit(json!({"kind":"model","actual":actual}))?;
                return Err(format!(
                    "Codex 实际使用了 {actual}，与请求的 {} 不同，已停止",
                    req.model
                )
                .into());
            }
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
                let before = std::mem::replace(usage, codex_usage(&first, &p["tokenUsage"]));
                // 额度用尽且未到恢复时间仍有新的用量，说明 Codex 正在使用付费额度。用尽时正好答完的不受影响。
                if before != *usage
                    && let Some(reset) = quota.spent(now())
                {
                    return Err(accounts::dispatch::spent(reset).into());
                }
            } else if settings::normalize("codex", u).4.is_some() {
                *usage = json!({"inputTokens":u["inputTokens"].as_i64(),"outputTokens":u["outputTokens"].as_i64(),"cachedInputTokens":u["cachedInputTokens"].as_i64(),"totalTokens":u["totalTokens"].as_i64()});
            }
        }
        if method == "turn/completed" && p["turn"]["id"] == turn {
            if p["turn"]["status"] != "completed" || answer.trim().is_empty() {
                let error = &p["turn"]["error"];
                if native.is_some() && error.is_object() {
                    return Err(codex_fault(error, quota.spent(now())).into());
                }
                if native.is_some() && p["turn"]["status"] == "interrupted" {
                    return Err("Codex 回合未完成 · 已被 Codex 中断".into());
                }
                return Err("终稿不完整".into());
            }
            if native.is_some() && req.dispatch.and_then(|d| d.standing()) == Some(false) {
                return Err(accounts::dispatch::RELOGIN.into());
            }
            return emit(json!({"kind":"final","text":answer,"usage":*usage}));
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
                answer = field(&p["item"], "text", 120000)?.to_owned();
                if native.is_some() {
                    emit(json!({"kind":"delta","text":"\n"}))?;
                }
            }
            // Codex 自行重试的断线不算失败，工具和回合继续。
            "error" if native.is_some() && p["willRetry"] == true => emit(json!({"kind":"alive",
                "text":format!("Codex 连接中断，正在自行重试 · {}", text(&p["error"]["message"]))}))?,
            "error" if native.is_some() => {
                return Err(codex_fault(&p["error"], quota.spent(now())).into());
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
            // 推理等过程不登记内容，只说明回合仍在进行。
            _ if native.is_some() => emit(json!({"kind":"alive"}))?,
            _ => {}
        }
    }
}

// 供应商可能在模型名后加发布日期或上下文标记，也可能把简称换成完整名称。
pub fn same_model(requested: &str, actual: &str) -> bool {
    let plain = |name: &str| {
        let name = name.split('[').next().unwrap_or_default();
        let base = name.rsplit_once('-').filter(|(_, date)| {
            date.len() == 8 && date.starts_with("20") && date.bytes().all(|c| c.is_ascii_digit())
        });
        base.map_or(name, |(base, _)| base).to_ascii_lowercase()
    };
    let (requested, actual) = (plain(requested), plain(actual));
    !requested.is_empty()
        && (requested == actual
            || matches!(requested.as_str(), "opus" | "sonnet" | "haiku" | "fable")
                && actual
                    .strip_prefix("claude-")
                    .is_some_and(|v| v.split('-').any(|p| p == requested)))
}

pub const LIMITED: &str = "Codex 自身的受管配置不允许本次执行所需的权限，未发送。限制来自 Codex 或所在组织的 requirements 配置，不是 e0。调整该配置后可在原任务重试";

// 不属于某个回合步骤的通知。额度用尽或开始使用付费用量时停止，其余只说明仍在进行。
fn claude_notice(msg: &V, emit: &mut impl FnMut(V) -> Result<()>) -> Result<bool> {
    match msg["kind"].as_str() {
        Some("quota") => Err(accounts::claude::spent(msg["reset"].as_i64()).into()),
        Some("alive") => {
            emit(json!({"kind":"alive","text":msg["text"]}))?;
            Ok(true)
        }
        _ => Ok(false),
    }
}

// SDK 子进程只转换消息。授权由宿主负责。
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
    let init = loop {
        let v = frame(&mut reader)?;
        // 接收之前也可能遇到接口重试、额度或登录问题。
        if req.mode.native().is_some() && claude_notice(&v, &mut emit)? {
            continue;
        }
        break v;
    };
    let named = |v: &V| match req.mode {
        Mode::Native(_) => same_model(req.model, text(&v["model"])),
        Mode::Analysis => v["model"] == req.model,
    };
    if init["kind"] == "invalid" && !text(&init["text"]).is_empty() {
        return Err(format!("Claude 会话没有开始 · {}", text(&init["text"])).into());
    }
    if init["kind"] != "accepted" || !named(&init) {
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
    let mut proof = false;
    let mut actual = String::new();
    let native = req.mode.native();
    loop {
        let msg = frame_within(&mut reader, if native.is_some() { WIDE } else { 524288 })?;
        if native.is_some() && msg["kind"] == "invalid" {
            let why = text(&msg["text"]);
            let gap = if why.is_empty() { "" } else { " · " };
            return Err(format!("Claude 会话中断或回执不完整{gap}{why}").into());
        }
        if native.is_some() && claude_notice(&msg, &mut emit)? {
            continue;
        }
        if msg["turn"] != turn {
            return Err("Claude 会话不一致".into());
        }
        if msg["kind"] == "final"
            && let Some(dispatch) = req.dispatch
        {
            if native.is_none() {
                dispatch.check_claude_receipt()?;
            } else if dispatch.standing() == Some(false) {
                return Err(accounts::claude::RELOGIN.into());
            }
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
                // 没有完成的回合同样耗用额度，有用量就登记。
                if msg["usage"]["output_tokens"].is_number() {
                    emit(json!({"kind":"usage","usage":msg["usage"]}))?;
                }
                let why = text(&msg["text"]);
                return Err(match text(&msg["error"]) {
                    "authentication_failed"
                    | "oauth_org_not_allowed"
                    | "account_on_hold"
                    | "verification_required" => {
                        format!("{} · {why}", accounts::claude::RELOGIN)
                    }
                    "billing_error" | "rate_limit" => {
                        format!("{} · {why}", accounts::claude::SPENT)
                    }
                    _ => format!("Claude 回合未完成 · {why}"),
                }
                .into());
            }
            // 实际模型以 Claude 每次回应中的名称为准，不用请求的名称代替。
            Some("proof") if native.is_some() => {
                let name = field(&msg, "model", 120)?;
                if name != actual {
                    actual = name.to_owned();
                    emit(json!({"kind":"model","actual":name}))?;
                }
                if !named(&msg) {
                    return Err(format!(
                        "Claude 实际使用了 {name}，与请求的 {} 不同，已停止",
                        req.model
                    )
                    .into());
                }
                proof = true;
            }
            Some("proof") if named(&msg) => proof = true,
            Some("final") if proof => {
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
    // 受管回合只按 Codex 给出的类别说明原因。提到额度或登录的普通文字不改变归类。
    #[test]
    fn codex_faults_follow_structured_facts() -> Result<()> {
        use accounts::dispatch::{CUT, LOST, RELOGIN, SPENT, UNSTARTED};
        let guard = guard::Guard::new("test")?;
        let tree = env::temp_dir();
        let run = |frames: &[V], prior: Prior<'static>, resume| {
            let mut sent = Vec::new();
            let mut events = Vec::new();
            let mut req = request();
            req.mode = Mode::Native(Native {
                guard: &guard,
                tree: &tree,
                resume,
                prior,
            });
            let data: String = frames.iter().map(|v| format!("{v}\n")).collect();
            let result = codex(
                req,
                data.as_bytes(),
                &mut sent,
                || Ok(()),
                |e| {
                    events.push(e);
                    Ok(())
                },
            );
            let reason = result.err().map(|e| e.to_string()).unwrap_or_default();
            (reason, events, String::from_utf8(sent).unwrap())
        };
        let new = Prior::default();
        let init = json!({"id":1,"result":{}});
        let opened = json!({"id":2,"result":{"thread":{"id":"t"},"modelProvider":"openai","model":"fixture","cwd":tree,"approvalPolicy":POLICY,"sandbox":{"type":"dangerFullAccess"}}});
        let turn = json!({"id":3,"result":{"turn":{"id":"r"}}});
        let start = [init.clone(), opened.clone(), turn.clone()];
        let error = |info: V, text: &str| json!({"method":"error","params":{"threadId":"t","turnId":"r","willRetry":false,"error":{"message":text,"codexErrorInfo":info}}});
        let status = |code: i64| json!({"responseTooManyFailedAttempts":{"httpStatusCode":code}});
        for (last, expected) in [
            (error(json!("unauthorized"), "x"), RELOGIN),
            (error(status(401), "x"), RELOGIN),
            (error(json!("usageLimitExceeded"), "x"), SPENT),
            (error(status(429), "x"), SPENT),
            (error(status(503), "usage limit"), CUT),
            (
                error(json!("badRequest"), "请重新登录"),
                "Codex 回合未完成 · 请重新登录",
            ),
            (
                error(V::Null, "usage limit reached"),
                "Codex 回合未完成 · usage limit reached",
            ),
            (
                json!({"method":"account/updated","params":{"authMode":null}}),
                RELOGIN,
            ),
            (
                json!({"method":"turn/completed","params":{"threadId":"t","turn":{"id":"r","status":"interrupted","error":null}}}),
                "Codex 回合未完成 · 已被 Codex 中断",
            ),
        ] {
            let frames = [&start[..], &[last]].concat();
            let (reason, _, _) = run(&frames, new, None);
            assert!(reason.starts_with(expected), "{reason}");
        }
        // 断线按所处步骤说明，正文发出之后才说无法确认。
        for (count, expected) in [(0, UNSTARTED), (1, UNSTARTED), (2, LOST), (3, CUT)] {
            let (reason, events, sent) = run(&start[..count], new, None);
            assert_eq!(reason, expected);
            assert_eq!(sent.contains(request().prompt), count >= 2);
            assert_eq!(events.iter().any(|e| e["kind"] == "thread"), count >= 2);
        }
        // 额度用尽后又有新用量，只在仍未恢复时停止。每次请求 46，先报告额度再报告用量。
        let limits =
            |v: V| json!({"method":"account/rateLimits/updated","params":{"rateLimits":v}});
        let used = |n: i64| {
            json!({"method":"thread/tokenUsage/updated","params":{"threadId":"t","turnId":"r","tokenUsage":{
                "last":{"inputTokens":40,"outputTokens":6,"totalTokens":46},
                "total":{"inputTokens":40*n,"outputTokens":6*n,"totalTokens":46*n}}}})
        };
        let done = [
            json!({"method":"item/completed","params":{"threadId":"t","turnId":"r","item":{"type":"agentMessage","id":"m","text":"完成"}}}),
            json!({"method":"turn/completed","params":{"threadId":"t","turn":{"id":"r","status":"completed"}}}),
        ];
        let (past, later) = (now() / 1000 - 1, now() / 1000 + 3600);
        let full = |reset: i64| json!({"primary":{"usedPercent":100,"resetsAt":reset}});
        let fresh = json!({"primary":{"usedPercent":3,"resetsAt":later}});
        for (updates, stopped) in [
            (vec![full(later)], true),
            // 已到恢复时间，新的额度通知还没有到。
            (vec![full(past)], false),
            // 提前恢复，有明确的新读数。
            (vec![full(later), fresh.clone()], false),
            // 恢复后再次用尽。
            (vec![full(past), full(later)], true),
            // 只更新次窗口，主窗口仍未恢复。
            (
                vec![full(later), json!({"secondary":{"usedPercent":3}})],
                true,
            ),
            (
                vec![json!({"limitId":"other","primary":{"usedPercent":100}})],
                false,
            ),
            (
                vec![json!({"rateLimitReachedType":"rate_limit_reached"})],
                true,
            ),
            (
                vec![json!({"rateLimitReachedType":"rate_limit_reached"}), fresh],
                false,
            ),
        ] {
            let told = format!("{updates:?}");
            let updates = updates.into_iter().map(limits);
            let frames: Vec<V> = start
                .iter()
                .cloned()
                .chain([used(1)])
                .chain(updates)
                .chain([used(2)])
                .chain(done.clone())
                .collect();
            let (reason, events, _) = run(&frames, new, None);
            let last = events.last().ok_or("缺事件")?;
            assert_eq!(last["usage"]["totalTokens"], 92, "{told} {events:?}");
            if stopped {
                assert!(reason.starts_with(SPENT), "{told} {reason}");
            } else {
                assert_eq!(
                    (reason.as_str(), text(&last["kind"])),
                    ("", "final"),
                    "{told}"
                );
            }
        }
        // 两个窗口都用尽时，以较晚恢复的为准。先恢复的一个不影响另一个。
        let mut quota = Quota::default();
        quota.update(
            &json!({"limitId":"codex","primary":{"usedPercent":100,"resetsAt":5},"secondary":{"usedPercent":100,"resetsAt":9}}),
            0,
        );
        assert_eq!(quota.spent(0), Some(Some(9000)));
        assert_eq!(quota.spent(5000), Some(Some(9000)));
        assert_eq!(quota.spent(9000), None);

        // 读取配置时先到的通知不影响结果，询问一律不应答，也不当作答复。
        let answer = |config: V| json!({"id":4,"result":{"config":config}});
        let good = json!({"model_provider":"openai","mcp_servers":{"a":{}}});
        let read = |frames: &[V]| {
            let data: String = frames.iter().map(|v| format!("{v}\n")).collect();
            let mut sent = Vec::new();
            codex_config(&mut data.as_bytes(), &mut sent, &tree)
                .map(|v| (v, String::from_utf8(sent).unwrap()))
        };
        let warning = json!({"method":"configWarning","params":{"summary":"项目配置未受信任","details":null}});
        let ask = json!({"id":4,"method":"currentTime/read","params":{}});
        let notices = vec![warning; 20];
        let (disabled, sent) = read(&[&notices[..], &[ask, answer(good)]].concat())?;
        assert_eq!(disabled, json!({"a":{"enabled":false}}));
        assert!(sent.contains("-32601"));
        for bad in [
            answer(json!({"model_provider":"other"})),
            json!({"id":4,"error":{"message":"x"}}),
            json!({"id":9,"result":{"config":{"model_provider":"openai"}}}),
        ] {
            let error = read(&[bad]).unwrap_err().to_string();
            assert_eq!(error, accounts::dispatch::PROVIDER);
        }

        // 续接先读原会话的记录，再发送正文。没有等到回执的一轮，与更早的回合区分开。
        for (prior, turns, expected) in [
            (
                Some("a"),
                json!([{"id":"a","status":"completed"}]),
                "记录上一轮已完成",
            ),
            (
                Some("a"),
                json!([{"id":"a","status":"interrupted"},{"id":"b","status":"completed"}]),
                "没有完成（interrupted）",
            ),
            (
                Some("a"),
                json!([{"id":"b","status":"completed"}]),
                "没有找到上一轮",
            ),
        ] {
            let read = json!({"id":5,"result":{"thread":{"id":"t","turns":turns}}});
            let frames = [init.clone(), opened.clone(), read, turn.clone()];
            let prior = Prior {
                turn: prior,
                lost: false,
            };
            let (_, events, sent) = run(&frames, prior, Some("t"));
            let note = events
                .iter()
                .find(|e| e["kind"] == "reconciled")
                .ok_or("缺对账")?;
            assert!(text(&note["text"]).contains(expected), "{note}");
            assert!(sent.find("thread/read") < sent.find(request().prompt));
        }
        for (turns, expected) in [
            (json!([{"id":"a","status":"completed"}]), "没有收到上一轮"),
            (
                json!([{"id":"a","status":"completed"},{"id":"b","status":"failed"}]),
                "没有完成（failed）",
            ),
        ] {
            let read = json!({"id":5,"result":{"thread":{"id":"t","turns":turns}}});
            let frames = [init.clone(), opened.clone(), read, turn.clone()];
            let prior = Prior {
                turn: Some("a"),
                lost: true,
            };
            let (_, events, _) = run(&frames, prior, Some("t"));
            assert!(
                events.iter().any(|e| text(&e["text"]).contains(expected)),
                "{events:?}"
            );
        }
        // 权限与要求不符时不发送正文。
        for (key, value) in [
            ("approvalPolicy", json!("never")),
            ("sandbox", json!({"type":"readOnly"})),
            ("cwd", json!("/")),
        ] {
            let mut other = opened.clone();
            other["result"][key] = value;
            let (_, _, sent) = run(&[init.clone(), other, turn.clone()], new, None);
            assert!(!sent.contains(request().prompt), "{key}");
        }
        Ok(())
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
            json!({"id":7,"method":"item/tool/call","params":{"threadId":"t","turnId":"r","tool":"write","callId":"c","arguments":{"text":"内容"}}}),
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
}
