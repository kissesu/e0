// 仅做供应商协议转换。模型消息不是本机控制帧，发送许可来自数据库写者。
use super::*;
use std::process::Command;

pub mod event;
use event::{Event, Reply, Tools};

pub fn command(name: &str, model: &str, mode: &str) -> Result<Command> {
    if name == "claude" {
        if model.starts_with('-') {
            return Err(accounts::claude::SDK.into());
        }
        let path = native(name).map_err(|_| accounts::claude::SDK)?;
        let (electron, bridge) = claude_runtime().map_err(|_| accounts::claude::RUNTIME)?;
        let mut command = Command::new(electron);
        command.arg(bridge).arg(path).arg(model).arg(mode);
        return Ok(command);
    }
    if name != "codex" || model.starts_with('-') {
        return Err("无效的供应商或模型".into());
    }
    let path = native(name)?;
    let mut command = Command::new(&path);
    command.args([
        "app-server",
        "--listen",
        "stdio://",
        "--disable",
        "hooks",
        "--disable",
        "plugins",
        "--disable",
        "shell_tool",
        "--disable",
        "apps",
        "--disable",
        "browser_use",
        "--disable",
        "computer_use",
    ]);
    Ok(command)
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
    pub managed: bool,
    pub ordinary: bool,
    pub model: &'a str,
    pub prompt: &'a str,
    pub dir: &'a Path,
}
pub(super) fn frame(reader: &mut impl BufRead) -> Result<V> {
    let mut line = String::new();
    let n = reader.take(524289).read_line(&mut line)?;
    if n == 0 || n > 524288 || !line.ends_with('\n') {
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

fn schema() -> V {
    json!({"type":"object","properties":{"lineY":{"type":"integer","enum":[90]}},"required":["lineY"],"additionalProperties":false})
}

pub fn codex(
    req: Request<'_>,
    mut reader: impl BufRead,
    mut input: impl Write,
    handoff: impl FnOnce() -> Result<()>,
    mut emit: impl FnMut(Event) -> Result<Reply>,
) -> Result<()> {
    let mut permit = Some(handoff);
    let mut tools = Tools::default();
    let mut stage = 1;
    let mut thread = String::new();
    let mut turn = String::new();
    let mut answer = String::new();
    let mut called = false;
    write_frame(
        &mut input,
        json!({"id":1,"method":"initialize","params":{
        "capabilities":{"experimentalApi":req.managed},"clientInfo":{"name":"e0_preview","title":"e0","version":"2.0.0"}}}),
    )?;
    loop {
        let m = if stage == 2 && req.dispatch.is_some() {
            accounts::response(|| frame(&mut reader))?
        } else {
            frame(&mut reader)?
        };
        let (p, r) = (&m["params"], &m["result"]);
        if !m["error"].is_null() {
            return Err("模型请求失败".into());
        }
        let method = m["method"].as_str().unwrap_or_default();
        if !method.is_empty() && m.get("id").is_some() {
            if req.managed {
                let current = !turn.is_empty()
                    && p["threadId"] == thread
                    && p["turnId"] == turn
                    && answer.is_empty()
                    && (m["id"].is_i64() || m["id"].as_str().is_some_and(|s| !s.is_empty()));
                if current && let Some(ask) = tools.codex_request(&m) {
                    let call = ask.call.clone();
                    let reply = emit(Event::Approval(ask));
                    let allowed = matches!(reply, Ok(Reply::Allow));
                    if !allowed {
                        tools.deny(&call);
                    }
                    write_frame(
                        &mut input,
                        json!({"id":m["id"],"result":{"decision":if allowed{"accept"}else{"decline"}}}),
                    )?;
                    reply?;
                    continue;
                }
                if !current || method != "item/tool/call" || called {
                    return Err("未授权或错序的工具调用".into());
                }
                let result = emit(Event::Invoke {
                    call: p["callId"].as_str().unwrap_or_default().into(),
                    tool: p["tool"].as_str().unwrap_or_default().into(),
                    args: p["arguments"].clone(),
                });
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
                    if req.ordinary && req.managed {
                        start["params"]["dynamicTools"] = json!([{"name":"append_text","description":"向已确认文件追加文字","inputSchema":{"type":"object","properties":{"text":{"type":"string","minLength":1,"maxLength":8192}},"required":["text"],"additionalProperties":false}}]);
                        start["params"]["developerInstructions"] =
                            json!("仅调用一次 append_text，成功后给出终稿。");
                    } else if req.managed {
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
                    write_frame(
                        &mut input,
                        json!({"id":3,"method":"turn/start","params":{
                        "threadId":thread,"input":[{"type":"text","text":req.prompt,"text_elements":[]}],
                        "model":req.model,"approvalPolicy":"never","sandboxPolicy":{"type":"readOnly","networkAccess":false}}}),
                    )?;
                }
                3 => {
                    turn = field(&r["turn"], "id", 200)?.to_owned();
                    emit(Event::Accepted {
                        turn: turn.clone(),
                        model: req.model.into(),
                    })?;
                }
                _ => return Err("未请求的响应".into()),
            }
            stage += 1;
            continue;
        }
        if req.managed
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
            if settings::normalize("codex", u).4.is_some() {
                emit(Event::Usage(
                    json!({"inputTokens":u["inputTokens"].as_i64(),"outputTokens":u["outputTokens"].as_i64(),"cachedInputTokens":u["cachedInputTokens"].as_i64(),"totalTokens":u["totalTokens"].as_i64()}),
                ))?;
            }
        }
        if method == "turn/completed" && p["turn"]["id"] == turn {
            if p["turn"]["status"] != "completed" || answer.trim().is_empty() {
                emit(Event::Interrupted("终稿不完整".into()))?;
                return Err("终稿不完整".into());
            }
            return emit(Event::Final(answer)).map(drop);
        }
        if p["turnId"] != turn {
            continue;
        }
        match method {
            "item/agentMessage/delta" => {
                if let Some(text) = p["delta"].as_str() {
                    emit(Event::Text(text.into()))?;
                }
            }
            "item/completed"
                if p["item"]["type"] == "agentMessage" && p["item"]["phase"] != "commentary" =>
            {
                if req.managed && (!called || !answer.is_empty()) {
                    return Err("终稿顺序错误".into());
                }
                answer = field(&p["item"], "text", 120000)?.to_owned();
            }
            "error" => {
                emit(Event::Interrupted("模型回合失败".into()))?;
                return Err("模型回合失败".into());
            }
            _ if req.managed => {
                if let Some(event) = tools.codex_notice(&m) {
                    emit(event)?;
                }
            }
            _ => {}
        }
    }
}

// SDK 子进程只转换消息。授权与写入由宿主负责，工具成功回执须等实际写入。
pub fn claude(
    req: Request<'_>,
    mut reader: impl BufRead,
    mut input: impl Write,
    handoff: impl FnOnce() -> Result<()>,
    mut emit: impl FnMut(Event) -> Result<Reply>,
) -> Result<()> {
    let mut tools = Tools::default();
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
    emit(Event::Accepted {
        turn: turn.into(),
        model: req.model.into(),
    })?;
    let mut written = false;
    let mut proof = false;
    loop {
        let msg = frame(&mut reader)?;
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
                emit(Event::Text(msg["text"].as_str().unwrap_or_default().into()))?;
            }
            // 桥接转交的 SDK 原始消息。官方工具执行前等待宿主判定。
            Some("native") if req.managed => {
                for event in tools.claude(&msg["message"]) {
                    let Event::Approval(ask) = event else {
                        emit(event)?;
                        continue;
                    };
                    let call = ask.call.clone();
                    let reply = emit(Event::Approval(ask));
                    let answer = match &reply {
                        Ok(Reply::Allow) => json!({"ok":true,"call":call}),
                        Ok(Reply::Deny(reason)) => json!({"ok":false,"call":call,"reason":reason}),
                        _ => json!({"ok":false,"call":call,"reason":"宿主未放行"}),
                    };
                    if answer["ok"] != true {
                        tools.deny(&call);
                    }
                    write_frame(&mut input, answer)?;
                    reply?;
                }
                proof = false;
            }
            Some("invoke")
                if req.managed
                    && !written
                    && if req.ordinary {
                        msg["tool"] == "append_text"
                    } else {
                        msg["tool"] == "layout" && msg["args"] == json!({"lineY":90})
                    } =>
            {
                let call = field(&msg, "call", 128)?;
                if msg["call"] != call {
                    return Err("工具调用标识无效".into());
                }
                emit(Event::Invoke {
                    call: call.into(),
                    tool: field(&msg, "tool", 128)?.into(),
                    args: msg["args"].clone(),
                })?;
                write_frame(&mut input, json!({"ok":true,"call":call}))?;
                written = true;
                proof = false;
            }
            Some("proof") if msg["model"] == req.model => proof = true,
            Some("final") if proof && (!req.managed || written) => {
                let text = field(&msg, "text", 120000)?.to_owned();
                emit(Event::Usage(msg["usage"].clone()))?;
                return emit(Event::Final(text)).map(drop);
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
            managed: false,
            ordinary: false,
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
            let emit = |_| -> Result<Reply> { panic!("不应交付") };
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
                    assert!(matches!(e, Event::Accepted { .. }));
                    Ok(Reply::Done)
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
            req.managed = case != "只读";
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
                    if matches!(e, Event::Invoke { .. }) {
                        calls += 1;
                        if case == "撤权" {
                            return Err("已撤权".into());
                        }
                    }
                    delivered |= matches!(e, Event::Final(_));
                    Ok(Reply::Done)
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
