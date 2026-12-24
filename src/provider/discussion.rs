// 项目讨论的供应商协议。首轮、续接和重启后续聊共用同一组只读参数，供应商确认只读后才开始作答。
use super::*;
use std::collections::{HashMap, HashSet, VecDeque};
mod files;

#[derive(Clone)]
pub struct File {
    pub name: String,
    pub kind: String,
    pub path: PathBuf,
}
#[derive(Clone)]
pub struct Talk {
    pub provider: String,
    pub model: String,
    // 未绑定仓库时不提供文件工具，此时工作目录是本项目的附件目录。
    pub read: bool,
    pub dir: PathBuf,
    pub note: String,
    pub history: String,
    pub text: String,
    pub resume: Option<String>,
    pub files: Vec<File>,
}
impl Talk {
    // 续接的会话已有上文，新会话才带上近期记录。
    fn prompt(&self) -> String {
        match self.resume {
            Some(_) => self.text.clone(),
            None => format!("{}{}", self.history, self.text),
        }
    }
}
fn image(kind: &str) -> bool {
    matches!(
        kind,
        "image/png" | "image/jpeg" | "image/gif" | "image/webp"
    )
}

// 正式窗口使用本机客户端自己的登录。其余实例只运行临时目录内的协议替身，会话也留在数据目录。
fn home(root: &Path, name: &str) -> Result<PathBuf> {
    if accounts::dispatch::preview() {
        return Ok(PathBuf::from(env::var_os("HOME").ok_or("缺少用户目录")?).canonicalize()?);
    }
    accounts::dispatch::fixture(&native(name)?, root, name)
        .map_err(|_| "隔离实例只运行临时目录内的模型替身")?;
    let home = root.join("chat-home");
    fs::create_dir_all(&home)?;
    Ok(home.canonicalize()?)
}
// 只带普通环境变量。密钥、令牌和 SSH 代理都不传给讨论进程。
fn environment(command: &mut Command, home: &Path) -> Result<()> {
    command.env_clear();
    toolchain(command)?;
    command.env_remove("SSH_AUTH_SOCK").env("HOME", home);
    if accounts::dispatch::preview() {
        // 从终端启动时可能设置了代理或配置位置，缺少时无法连接或找不到登录。
        for name in [
            "CODEX_HOME",
            "CLAUDE_CONFIG_DIR",
            "HTTP_PROXY",
            "HTTPS_PROXY",
            "ALL_PROXY",
            "NO_PROXY",
            "http_proxy",
            "https_proxy",
            "all_proxy",
            "no_proxy",
            "SSL_CERT_FILE",
            "NODE_EXTRA_CA_CERTS",
        ] {
            if let Some(value) = env::var_os(name) {
                command.env(name, value);
            }
        }
    }
    Ok(())
}

pub fn command(root: &Path, talk: &Talk) -> Result<Command> {
    if talk.model.starts_with('-') {
        return Err("模型名称不合法".into());
    }
    let missing = |_| {
        format!(
            "没有找到可用的 {} 原生客户端，请先安装并登录",
            talk.provider
        )
    };
    let program = native(&talk.provider).map_err(missing)?;
    let home = home(root, &talk.provider)?;
    if talk.provider == "claude" {
        let (electron, bridge) = claude_runtime()?;
        let mut command = Command::new(electron);
        environment(&mut command, &home)?;
        command
            .arg(bridge)
            .arg(program)
            .arg(&talk.model)
            .args(["discussion", "login"])
            .env("ELECTRON_RUN_AS_NODE", "1")
            .env("USER", accounts::username()?);
        return Ok(command);
    }
    let mut command = Command::new(program);
    environment(&mut command, &home)?;
    arguments(&mut command);
    if root.join("codex-identity").exists() {
        // 已为 e0 单独登录时沿用该账号，不切回终端账号。
        accounts::app_home(&mut command, root)?;
    }
    Ok(command)
}

// 本机和受信任仓库的 .rules 可以放行命令，匹配的命令在 Codex 沙箱外运行，App Server 没有忽略这些规则的参数。
// 因此讨论关闭全部命令工具，规则无从生效，文件由 e0 的读取工具提供。改文件工具受只读沙箱约束，不受规则影响。
// unified_exec 只决定命令怎样执行，在 macOS 上关不掉。shell_tool 关闭后，模型收到的工具里就没有命令，
// 见 native 中用真实 Codex 的核对。
const COMMANDS: &str = "shell_tool";
fn arguments(command: &mut Command) {
    command.args(["app-server", "--listen", "stdio://"]);
    for feature in [
        "hooks",
        "plugins",
        "apps",
        "browser_use",
        "computer_use",
        COMMANDS,
    ] {
        command.args(["--disable", feature]);
    }
    // 进程默认值也设为只读，线程和回合还会各指定一次。
    command.args([
        "-c",
        "sandbox_mode=\"read-only\"",
        "-c",
        "approval_policy=\"never\"",
        "-c",
        "notify=[]",
    ]);
}

// 模型列表由官方客户端给出，不联系模型。
pub fn models(root: &Path) -> Result<V> {
    let program = native("codex")?;
    let home = home(root, "codex")?;
    let mut command = Command::new(program);
    environment(&mut command, &home)?;
    command.args(["debug", "models"]).current_dir(&home);
    let raw = capture(command, Duration::from_secs(15), 8_000_000)?;
    let data: V = serde_json::from_slice(&raw)?;
    let list = data
        .as_array()
        .or(data["models"].as_array())
        .ok_or("模型列表格式错误")?;
    Ok(V::Array(
        list.iter()
            .filter(|m| m["visibility"] != "hide")
            .filter_map(|m| {
                let id = m["slug"].as_str()?;
                Some(json!({"id":id,"name":m["display_name"].as_str().unwrap_or(id)}))
            })
            .collect(),
    ))
}
fn capture(mut command: Command, limit: Duration, size: u64) -> Result<Vec<u8>> {
    use std::{os::unix::process::CommandExt, process::Stdio};
    let mut child = command
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let out = child.stdout.take().ok_or("缺少输出")?;
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut raw = Vec::new();
        let read = out.take(size + 1).read_to_end(&mut raw).map(|_| raw);
        let _ = tx.send(read);
    });
    let raw = rx.recv_timeout(limit);
    unsafe {
        libc::kill(-(child.id() as i32), libc::SIGKILL);
    }
    let _ = child.wait();
    let raw = raw.map_err(|_| "读取模型列表超时")??;
    if raw.len() as u64 > size {
        return Err("模型列表过长".into());
    }
    Ok(raw)
}

pub fn run(
    talk: &Talk,
    reader: impl BufRead,
    input: impl Write,
    emit: impl FnMut(V) -> Result<()>,
) -> Result<()> {
    if talk.provider == "claude" {
        claude(talk, reader, input, emit)
    } else {
        codex(talk, reader, input, emit)
    }
}

// 讨论不接受任何越过只读的询问，也没有供应商自己的界面可用。
fn refuse(input: &mut impl Write, m: &V) -> Result<()> {
    let reply = match m["method"].as_str() {
        Some("item/commandExecution/requestApproval" | "item/fileChange/requestApproval") => {
            json!({"id":m["id"],"result":{"decision":"decline"}})
        }
        _ => {
            json!({"id":m["id"],"error":{"code":-32601,"message":"项目讨论只读，e0 不支持该请求"}})
        }
    };
    write_frame(input, reply)
}
// 外层错误表示通道中断，内层错误是供应商的答复。
fn rpc(
    reader: &mut impl BufRead,
    input: &mut impl Write,
    queue: &mut VecDeque<V>,
    id: u64,
    method: &str,
    params: V,
) -> Result<std::result::Result<V, String>> {
    write_frame(input, json!({"id":id,"method":method,"params":params}))?;
    loop {
        let mut m = frame_within(reader, WIDE)?;
        if m["method"].is_string() {
            if m.get("id").is_some() {
                refuse(input, &m)?;
            } else {
                queue.push_back(m);
            }
            continue;
        }
        if m["id"] != id {
            return Err("Codex 响应顺序错误".into());
        }
        if !m["error"].is_null() || !m["result"].is_object() {
            return Ok(Err(text(&m["error"]["message"]).to_owned()));
        }
        return Ok(Ok(m["result"].take()));
    }
}

// 由当前版本自己列出功能开关，确认命令工具确实关闭。返回无法确认的原因。
fn commands_open(
    reader: &mut impl BufRead,
    input: &mut impl Write,
    queue: &mut VecDeque<V>,
    thread: &str,
) -> Result<Option<String>> {
    let mut found = HashMap::new();
    let mut params = json!({"threadId":thread,"limit":200});
    for page in 0..20 {
        let list = match rpc(
            reader,
            input,
            queue,
            10 + page,
            "experimentalFeature/list",
            params.clone(),
        )? {
            Ok(list) => list,
            Err(e) => return Ok(Some(format!("Codex 无法列出功能开关 · {e}"))),
        };
        for f in list["data"].as_array().into_iter().flatten() {
            found.insert(text(&f["name"]).to_owned(), f["enabled"] != false);
        }
        params["cursor"] = list["nextCursor"].clone();
        if params["cursor"].is_null() {
            break;
        }
    }
    Ok(match found.get(COMMANDS) {
        Some(false) => None,
        Some(true) => Some(format!("Codex 没有关闭命令工具 {COMMANDS}")),
        None => Some(format!(
            "当前 Codex 版本没有 {COMMANDS} 开关，无法确认命令工具已关闭"
        )),
    })
}

enum Opened {
    Ready { thread: String, model: String },
    Unverified(String),
}
// 打开会话并核对只读。这一步不联系模型，问题要等核对通过才发送。
fn open(
    talk: &Talk,
    reader: &mut impl BufRead,
    input: &mut impl Write,
    queue: &mut VecDeque<V>,
) -> Result<Opened> {
    let mut call =
        |input: &mut _, id, method: &str, params| rpc(reader, input, queue, id, method, params);
    let init = call(
        input,
        1,
        "initialize",
        json!({"capabilities":{"experimentalApi":true},"clientInfo":{"name":"e0_preview","title":"e0","version":"2.0.0"}}),
    )??;
    accounts::check_init(&init)?;
    write_frame(input, json!({"method":"initialized","params":{}}))?;
    // 用户或仓库配置中的外部工具服务不受 Codex 沙箱约束，逐个停用。
    let config = call(
        input,
        2,
        "config/read",
        json!({"cwd":talk.dir,"includeLayers":false}),
    )?
    .map_err(|e| format!("无法读取 Codex 配置，未发送 · {e}"))?;
    let mut servers = json!({});
    if let Some(list) = config["config"]["mcp_servers"].as_object() {
        for name in list.keys() {
            servers[name] = json!({"enabled":false});
        }
    }
    let mut features = json!({});
    for name in [
        COMMANDS,
        "hooks",
        "plugins",
        "apps",
        "browser_use",
        "computer_use",
        "code_mode",
        "code_mode_only",
        "image_generation",
        "js_repl",
        "memories",
        "multi_agent",
        "multi_agent_v2",
        "request_permissions_tool",
        "shell_snapshot",
    ] {
        features[name] = json!(false);
    }
    let mut params = json!({
        "model":talk.model,"cwd":talk.dir,"approvalPolicy":"never","sandbox":"read-only",
        "developerInstructions":format!("{}\n{}", talk.note, files::GUIDE),
        "config":{"mcp_servers":servers,"features":features}});
    let method = match &talk.resume {
        Some(id) => {
            params["threadId"] = json!(id);
            params["excludeTurns"] = json!(true);
            "thread/resume"
        }
        None => {
            // 工具随会话保存，续接时由 Codex 恢复。
            params["ephemeral"] = json!(false);
            params["dynamicTools"] = files::specs();
            "thread/start"
        }
    };
    let opened = match call(input, 3, method, params)? {
        Ok(r) => r,
        Err(e) if talk.resume.is_some() => {
            return Ok(Opened::Unverified(format!("Codex 无法续接 · {e}")));
        }
        Err(e) => return Err(format!("Codex 无法开始会话 · {e}").into()),
    };
    let thread = field(&opened["thread"], "id", 200)?.to_owned();
    if talk.resume.as_ref().is_some_and(|id| *id != thread) {
        return Ok(Opened::Unverified("Codex 续接到了其他会话".into()));
    }
    if opened["sandbox"]["type"] != "readOnly" || opened["approvalPolicy"] != "never" {
        return Ok(Opened::Unverified(format!(
            "Codex 返回的权限是 {}",
            opened["sandbox"]["type"].as_str().unwrap_or("未知")
        )));
    }
    if let Some(why) = commands_open(reader, input, queue, &thread)? {
        return Ok(Opened::Unverified(why));
    }
    Ok(Opened::Ready {
        thread,
        model: opened["model"].as_str().unwrap_or(&talk.model).to_owned(),
    })
}

fn codex(
    talk: &Talk,
    mut reader: impl BufRead,
    mut input: impl Write,
    mut emit: impl FnMut(V) -> Result<()>,
) -> Result<()> {
    let mut queue = VecDeque::new();
    let (thread, model) = match open(talk, &mut reader, &mut input, &mut queue)? {
        Opened::Ready { thread, model } => (thread, model),
        Opened::Unverified(why) => return emit(json!({"kind":"unverified","text":why})),
    };
    let mut prompt = talk.prompt();
    let others: Vec<_> = talk.files.iter().filter(|f| !image(&f.kind)).collect();
    if !others.is_empty() {
        prompt.push_str("\n\n附件（可用 e0_read 读取）：");
        for f in others {
            prompt.push_str(&format!("\n{}: {}", f.name, f.path.display()));
        }
    }
    let mut items = vec![json!({"type":"text","text":prompt,"text_elements":[]})];
    for f in talk.files.iter().filter(|f| image(&f.kind)) {
        items.push(json!({"type":"localImage","path":f.path}));
    }
    queue.clear();
    let started = rpc(
        &mut reader,
        &mut input,
        &mut queue,
        4,
        "turn/start",
        json!({"threadId":thread,"input":items,"cwd":talk.dir,"model":talk.model,
            "approvalPolicy":"never","sandboxPolicy":{"type":"readOnly","networkAccess":false}}),
    )?
    .map_err(|e| format!("Codex 未接收本轮 · {e}"))?;
    let turn = field(&started["turn"], "id", 200)?.to_owned();
    emit(json!({"kind":"accepted","thread":thread,"turn":turn,"model":model}))?;

    let (mut first, mut usage, mut failure) = (V::Null, V::Null, String::new());
    let mut open = HashSet::new();
    // 一轮可能有多段文字，段间空一行。未逐字上报的段落在完成时补上。
    let (mut said, mut current) = (false, String::new());
    loop {
        let m = match queue.pop_front() {
            Some(m) => m,
            None => frame_within(&mut reader, WIDE)?,
        };
        let p = &m["params"];
        if m["method"].is_string() && m.get("id").is_some() {
            let own = p["threadId"] == thread && p["turnId"] == turn;
            if m["method"] != "item/tool/call" || !own {
                refuse(&mut input, &m)?;
                continue;
            }
            let (tool, args) = (text(&p["tool"]), &p["arguments"]);
            let key = field(p, "callId", 128)?;
            let (name, target) = files::describe(tool, args);
            emit(json!({"kind":"tool","call":key,"tool":name,"target":target,"state":"started"}))?;
            let found = files::call(talk, tool, args);
            let state = if found.is_ok() { "completed" } else { "failed" };
            emit(json!({"kind":"tool","call":key,"tool":name,"state":state}))?;
            let body = found.as_ref().map_or_else(|e| e.to_string(), String::clone);
            write_frame(
                &mut input,
                json!({"id":m["id"],"result":{"success":found.is_ok(),
                    "contentItems":[{"type":"inputText","text":body}]}}),
            )?;
            continue;
        }
        if p["threadId"] != thread {
            continue;
        }
        let method = text(&m["method"]);
        if method == "turn/completed" && p["turn"]["id"] == turn {
            let reason = text(&p["turn"]["error"]["message"]);
            if p["turn"]["status"] == "completed" && failure.is_empty() {
                return emit(json!({"kind":"final","usage":usage}));
            }
            let reason = if reason.is_empty() { &failure } else { reason };
            return emit(json!({"kind":"failed","usage":usage,
                "text":if reason.is_empty() { "Codex 回合未完成" } else { reason }}));
        }
        if p["turnId"] != turn {
            continue;
        }
        match method {
            "thread/tokenUsage/updated"
                if settings::normalize("codex", &p["tokenUsage"]["total"])
                    .4
                    .is_some() =>
            {
                if first.is_null() {
                    first = p["tokenUsage"].clone();
                }
                usage = codex_usage(&first, &p["tokenUsage"]);
                // 中途停止时没有完成通知，用量以最近一次上报为准。
                emit(json!({"kind":"usage","usage":usage}))?;
            }
            "item/agentMessage/delta" if p["delta"].is_string() => {
                let item = text(&p["itemId"]);
                if said && item != current {
                    emit(json!({"kind":"delta","text":"\n\n"}))?;
                }
                said = true;
                item.clone_into(&mut current);
                emit(json!({"kind":"delta","text":p["delta"]}))?;
            }
            "item/completed" if p["item"]["type"] == "agentMessage" => {
                let item = text(&p["item"]["id"]);
                if !said || item != current {
                    if said {
                        emit(json!({"kind":"delta","text":"\n\n"}))?;
                    }
                    said = true;
                    item.clone_into(&mut current);
                    emit(json!({"kind":"delta","text":text(&p["item"]["text"])}))?;
                }
            }
            // 命令工具已经关闭，仍出现命令说明核对不成立，立即结束进程。
            "item/started" | "item/completed" if p["item"]["type"] == "commandExecution" => {
                return emit(json!({"kind":"failed","halt":true,"usage":usage,
                    "text":"Codex 运行了未开放的命令，已停止"}));
            }
            // 读取工具在收到请求时已经登记。
            "item/started" | "item/completed" if p["item"]["type"] == "dynamicToolCall" => {}
            "item/started" | "item/completed" => {
                let item = &p["item"];
                let Some((tool, target)) = codex_tool(item) else {
                    continue;
                };
                let key = field(item, "id", 128)?;
                if open.insert(key.to_owned()) {
                    emit(
                        json!({"kind":"tool","call":key,"tool":tool,"target":target,"state":"started"}),
                    )?;
                }
                if method == "item/completed" {
                    let state = match item["status"].as_str() {
                        Some("failed") => "failed",
                        Some("declined") => "denied",
                        _ if item["exitCode"].as_i64().is_some_and(|c| c != 0) => "failed",
                        _ => "completed",
                    };
                    emit(json!({"kind":"tool","call":key,"tool":tool,"state":state}))?;
                }
            }
            "error" if p["willRetry"] != true => {
                failure = text(&p["error"]["message"]).to_owned();
            }
            _ => {}
        }
    }
}

// SDK 桥负责转换消息并核对只读，附件由桥按路径读取，正文不经过命令行。
fn claude(
    talk: &Talk,
    mut reader: impl BufRead,
    mut input: impl Write,
    mut emit: impl FnMut(V) -> Result<()>,
) -> Result<()> {
    let files: Vec<_> = talk
        .files
        .iter()
        .map(|f| json!({"name":f.name,"type":f.kind,"path":f.path}))
        .collect();
    write_frame(
        &mut input,
        json!({"cwd":talk.dir,"note":talk.note,"resume":talk.resume,"read":talk.read,
            "prompt":talk.prompt(),"files":files}),
    )?;
    loop {
        let mut m = frame_within(&mut reader, WIDE)?;
        match m["kind"].as_str() {
            Some("ready") => {}
            Some("accepted") => {
                // Claude 的会话号同时用于续接。
                m["thread"] = m["turn"].clone();
                if talk.resume.as_ref().is_some_and(|v| m["thread"] != **v) {
                    return emit(json!({"kind":"unverified","text":"Claude 续接到了其他会话"}));
                }
                emit(m)?;
            }
            Some("delta" | "tool" | "limit") => emit(m)?,
            Some("final" | "failed" | "unverified") => return emit(m),
            _ => return Err("Claude 会话中断或回执不完整".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn talk(provider: &str, resume: Option<&str>) -> Talk {
        Talk {
            provider: provider.into(),
            model: "fixture".into(),
            read: true,
            dir: env!("CARGO_MANIFEST_DIR").into(),
            note: "说明".into(),
            history: "此前记录\n".into(),
            text: "合成输入".into(),
            resume: resume.map(str::to_owned),
            files: vec![],
        }
    }
    fn frames(sandbox: &str, thread: &str) -> String {
        [
            json!({"id":1,"result":{"userAgent":"codex_cli_rs/mock"}}),
            // 本机配置默认可写，并带有外部工具服务。
            json!({"id":2,"result":{"config":{"sandbox_mode":"danger-full-access","mcp_servers":{"writer":{"command":"x"}}}}}),
            json!({"id":3,"result":{"thread":{"id":thread},"model":"fixture","approvalPolicy":"never","sandbox":{"type":sandbox}}}),
            // 真实 Codex 在 macOS 上始终报告 unified_exec 开启。
            json!({"id":10,"result":{"data":[{"name":"hooks","enabled":false},{"name":"unified_exec","enabled":true}],"nextCursor":"2"}}),
            json!({"id":11,"result":{"data":[{"name":"shell_tool","enabled":false}],"nextCursor":null}}),
            json!({"id":4,"result":{"turn":{"id":"r"}}}),
            json!({"id":9,"method":"item/fileChange/requestApproval","params":{"threadId":"t","turnId":"r"}}),
            json!({"method":"item/started","params":{"threadId":"t","turnId":"r","item":{"type":"dynamicToolCall","id":"c","tool":"e0_read"}}}),
            json!({"id":20,"method":"item/tool/call","params":{"threadId":"t","turnId":"r","callId":"c","tool":"e0_read","arguments":{"path":"Cargo.toml"}}}),
            json!({"id":21,"method":"item/tool/call","params":{"threadId":"t","turnId":"r","callId":"d","tool":"e0_read","arguments":{"path":"没有的文件"}}}),
            // 其他会话的请求不执行。
            json!({"id":22,"method":"item/tool/call","params":{"threadId":"x","turnId":"r","callId":"e","tool":"e0_read","arguments":{"path":"Cargo.toml"}}}),
            json!({"method":"item/completed","params":{"threadId":"t","turnId":"r","item":{"type":"dynamicToolCall","id":"c","tool":"e0_read","status":"completed"}}}),
            json!({"method":"item/agentMessage/delta","params":{"threadId":"t","turnId":"r","itemId":"a","delta":"第一段"}}),
            json!({"method":"item/completed","params":{"threadId":"t","turnId":"r","item":{"type":"agentMessage","id":"a","text":"第一段"}}}),
            json!({"method":"item/completed","params":{"threadId":"t","turnId":"r","item":{"type":"agentMessage","id":"b","text":"第二段"}}}),
            json!({"method":"turn/completed","params":{"threadId":"t","turn":{"id":"r","status":"completed"}}}),
        ]
        .iter()
        .map(|v| format!("{v}\n"))
        .collect()
    }
    fn exchange(talk: &Talk, frames: &str) -> Result<(Vec<V>, Vec<V>)> {
        let (mut sent, mut events) = (Vec::new(), Vec::new());
        run(talk, frames.as_bytes(), &mut sent, |e| {
            events.push(e);
            Ok(())
        })?;
        let sent = String::from_utf8(sent)?
            .lines()
            .map(serde_json::from_str)
            .collect::<serde_json::Result<_>>()?;
        Ok((sent, events))
    }
    #[test]
    fn codex_rounds_always_ask_for_read_only() -> Result<()> {
        for resume in [None, Some("t")] {
            let (sent, events) = exchange(&talk("codex", resume), &frames("readOnly", "t"))?;
            let find = |method: &str| sent.iter().find(|m| m["method"] == method);
            let open = find(if resume.is_some() {
                "thread/resume"
            } else {
                "thread/start"
            })
            .ok_or("缺少会话请求")?;
            assert_eq!(open["params"]["sandbox"], "read-only");
            assert_eq!(open["params"]["approvalPolicy"], "never");
            assert_eq!(open["params"]["threadId"].as_str(), resume);
            let config = &open["params"]["config"];
            assert_eq!(config["mcp_servers"], json!({"writer":{"enabled":false}}));
            for feature in ["hooks", "plugins", "apps", "shell_tool"] {
                assert_eq!(config["features"][feature], false, "{feature}");
            }
            let turn = find("turn/start").ok_or("缺少回合请求")?;
            assert_eq!(turn["params"]["sandboxPolicy"]["type"], "readOnly");
            let prompt = turn["params"]["input"][0]["text"].as_str().unwrap();
            assert_eq!(prompt.contains("此前记录"), resume.is_none());
            // 越权询问一律拒绝。
            let denied = sent.iter().find(|m| m["id"] == 9).unwrap();
            assert_eq!(denied["result"]["decision"], "decline");
            assert_eq!(events[0]["kind"], "accepted");
            let text: String = events
                .iter()
                .filter(|e| e["kind"] == "delta")
                .map(|e| e["text"].as_str().unwrap())
                .collect();
            assert_eq!(text, "第一段\n\n第二段");
            // 新会话登记读取工具，续接时由 Codex 恢复。
            let tools = open["params"]["dynamicTools"].as_array();
            assert_eq!(tools.map(Vec::len), resume.is_none().then_some(3));
            // 读取结果只交给模型，记录里只有路径和结果。
            let answer = |id: i64| &sent.iter().find(|m| m["id"] == id).unwrap()["result"];
            assert_eq!(answer(20)["success"], true);
            let body = answer(20)["contentItems"][0]["text"].as_str().unwrap();
            assert!(body.starts_with("1\t[package]"));
            assert_eq!(answer(21)["success"], false);
            assert!(answer(22).is_null());
            let used: Vec<_> = events
                .iter()
                .filter(|e| e["kind"] == "tool")
                .map(|e| json!([e["tool"], e["target"], e["state"]]))
                .collect();
            assert_eq!(
                used,
                [
                    json!(["Read", "Cargo.toml", "started"]),
                    json!(["Read", null, "completed"]),
                    json!(["Read", "没有的文件", "started"]),
                    json!(["Read", null, "failed"])
                ]
            );
            assert!(!json!(events).to_string().contains("[package]"));
            assert_eq!(events.last().unwrap()["kind"], "final");
        }
        Ok(())
    }
    #[test]
    fn codex_without_read_only_proof_never_gets_the_prompt() -> Result<()> {
        let lost = frames("readOnly", "t").replace(
            r#""result":{"approvalPolicy":"never""#,
            r#""error":{"message":"no rollout found"},"x":{"approvalPolicy":"never""#,
        );
        for (resume, frames) in [
            (None, frames("workspaceWrite", "t")),
            (Some("t"), frames("dangerFullAccess", "t")),
            (Some("t"), frames("readOnly", "other")),
            (Some("t"), lost),
            // 开关不存在、没有关掉，或当前版本列不出开关，都不算核实。
            (None, frames("readOnly", "t").replace("shell_tool", "other")),
            (
                None,
                frames("readOnly", "t").replace(
                    r#""enabled":false,"name":"shell_tool""#,
                    r#""enabled":true,"name":"shell_tool""#,
                ),
            ),
            (
                Some("t"),
                frames("readOnly", "t").replace(
                    r#""id":10,"result""#,
                    r#""id":10,"error":{"message":"x"},"y""#,
                ),
            ),
        ] {
            let (sent, events) = exchange(&talk("codex", resume), &frames)?;
            assert!(!json!(sent).to_string().contains("合成输入"), "{resume:?}");
            assert_eq!(events.len(), 1);
            assert_eq!(events[0]["kind"], "unverified");
        }
        Ok(())
    }
    #[test]
    fn codex_command_after_verification_ends_the_round() -> Result<()> {
        let frames = frames("readOnly", "t").replacen("dynamicToolCall", "commandExecution", 1);
        let (sent, events) = exchange(&talk("codex", None), &frames)?;
        let end = events.last().unwrap();
        assert_eq!(
            (&end["kind"], &end["halt"]),
            (&json!("failed"), &json!(true))
        );
        assert!(!sent.iter().any(|m| m["id"] == 20));
        Ok(())
    }
    #[test]
    fn claude_reports_unverified_or_foreign_sessions() -> Result<()> {
        let accepted = r#"{"kind":"accepted","turn":"s","model":"fixture"}"#;
        for (resume, frames, kind) in [
            (
                Some("s"),
                format!("{accepted}\n{{\"kind\":\"final\"}}\n"),
                "final",
            ),
            (Some("old"), format!("{accepted}\n"), "unverified"),
            (
                None,
                "{\"kind\":\"unverified\",\"text\":\"Write\"}\n".into(),
                "unverified",
            ),
        ] {
            let frames = format!("{{\"kind\":\"ready\"}}\n{frames}");
            let (sent, events) = exchange(&talk("claude", resume), &frames)?;
            assert_eq!(sent[0]["read"], true);
            assert_eq!(sent[0]["resume"].as_str(), resume);
            assert_eq!(events.last().unwrap()["kind"], kind);
        }
        assert!(exchange(&talk("claude", None), "{\"kind\":\"invalid\"}\n").is_err());
        Ok(())
    }
}

// 用本机安装的真实 Codex 核对讨论只读。使用空白的临时目录，没有登录信息，模型由本机的替身接口代替，
// 其余网络指向不可用的地址，因此不联系真实模型。由 tests/native/run.cjs 运行。
#[cfg(all(test, feature = "native-acceptance"))]
mod native;
