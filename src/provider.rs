// 仅做供应商协议转换。模型消息不是本机控制帧，发送许可来自数据库写者。
use super::*;
use std::process::Command;

pub fn command(name: &str, model: &str) -> Result<Command> {
    if !matches!(name, "codex" | "claude") || model.starts_with('-') {
        return Err("无效的供应商或模型".into());
    }
    let path = env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .filter(|p| p.is_absolute())
        .map(|p| p.join(name))
        .find(|p| {
            p.metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
        .ok_or("未安装对应的原生模型程序")?
        .canonicalize()?;
    // 测试实例允许本机协议夹具，正式窗口拒绝脚本包装器。
    if env::args().nth(2).as_deref() != Some("--isolated") {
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
    let mut command = Command::new(path);
    if name == "codex" {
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
        ]);
    } else {
        command.args([
            "--bare",
            "--print",
            "--verbose",
            "--output-format",
            "stream-json",
            "--include-partial-messages",
            "--model",
            model,
            "--tools",
            "",
            "--permission-mode",
            "dontAsk",
            "--strict-mcp-config",
            "--mcp-config",
            r#"{"mcpServers":{}}"#,
            "--no-session-persistence",
            "--max-turns",
            "1",
        ]);
    }
    Ok(command)
}

pub struct Request<'a> {
    pub model: &'a str,
    pub prompt: &'a str,
    pub dir: &'a Path,
}
fn frame(reader: &mut impl BufRead) -> Result<V> {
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
fn write_frame(w: &mut impl Write, v: V) -> Result<()> {
    writeln!(w, "{v}")?;
    w.flush()?;
    Ok(())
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
    write_frame(
        &mut input,
        json!({"id":1,"method":"initialize","params":{
        "clientInfo":{"name":"rota_preview","title":"Rota","version":"2.0.0"}}}),
    )?;
    loop {
        let m = frame(&mut reader)?;
        let (p, r) = (&m["params"], &m["result"]);
        if !m["error"].is_null() {
            return Err("模型请求失败".into());
        }
        let method = m["method"].as_str().unwrap_or_default();
        if !method.is_empty() && m.get("id").is_some() {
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
                    write_frame(&mut input, json!({"method":"initialized","params":{}}))?;
                    write_frame(
                        &mut input,
                        json!({"id":2,"method":"thread/start","params":{
                        "model":req.model,"cwd":req.dir,"ephemeral":true,"approvalPolicy":"never","sandbox":"read-only",
                        "config":{"web_search":"disabled","features":{"shell_tool":false,"hooks":false}},
                        "developerInstructions":"只回答本轮问题，不运行工具。"}}),
                    )?;
                }
                2 => {
                    if r["model"] != req.model {
                        return Err("线程模型不一致".into());
                    }
                    thread = field(&r["thread"], "id", 200)?.to_owned();
                    permit.take().ok_or("未取得发送许可")?()?;
                    write_frame(
                        &mut input,
                        json!({"id":3,"method":"turn/start","params":{
                        "threadId":thread,"input":[{"type":"text","text":req.prompt,"text_elements":[]}],
                        "model":req.model,"approvalPolicy":"never","sandboxPolicy":{"type":"readOnly","networkAccess":false}}}),
                    )?;
                }
                3 => {
                    turn = field(&r["turn"], "id", 200)?.to_owned();
                    emit(json!({"kind":"accepted","model":req.model,"turn":turn}))?;
                }
                _ => return Err("未请求的响应".into()),
            }
            stage += 1;
            continue;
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
        if method == "turn/completed" && p["turn"]["id"] == turn {
            if p["turn"]["status"] != "completed" || answer.trim().is_empty() {
                return Err("终稿不完整".into());
            }
            return emit(json!({"kind":"final","text":answer}));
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
            }
            "error" => return Err("模型回合失败".into()),
            _ => {}
        }
    }
}

pub fn claude(
    req: Request<'_>,
    mut reader: impl BufRead,
    mut input: impl Write,
    handoff: impl FnOnce() -> Result<()>,
    mut emit: impl FnMut(V) -> Result<()>,
) -> Result<()> {
    handoff()?;
    input.write_all(req.prompt.as_bytes())?;
    input.flush()?;
    drop(input);
    let mut session = String::new();
    let mut proof = false;
    loop {
        let m = frame(&mut reader)?;
        let kind = m["type"].as_str().ok_or("缺少事件类型")?;
        if kind == "system" && m["subtype"] == "init" {
            if !session.is_empty() || m["model"] != req.model {
                return Err("初始化模型或会话无效".into());
            }
            session = field(&m, "session_id", 200)?.to_owned();
            emit(json!({"kind":"accepted","turn":session,"model":req.model}))?;
            continue;
        }
        if session.is_empty() || m["session_id"] != session {
            return Err("会话不一致".into());
        }
        match kind {
            "stream_event" => {
                let e = &m["event"];
                if e["type"] == "content_block_delta"
                    && e["delta"]["type"] == "text_delta"
                    && e["delta"]["text"].is_string()
                {
                    emit(json!({"kind":"delta","text":e["delta"]["text"]}))?;
                }
                if e["content_block"]["type"] == "tool_use" {
                    return Err("未授权的工具请求".into());
                }
            }
            "assistant" => {
                if m["message"]["model"] != req.model
                    || !m["error"].is_null()
                    || m["message"]["content"]
                        .as_array()
                        .is_some_and(|a| a.iter().any(|v| v["type"] == "tool_use"))
                {
                    return Err("实际模型不一致或发生工具调用".into());
                }
                proof = true;
            }
            "result" => {
                if !proof || m["subtype"] != "success" || m["is_error"] == true {
                    return Err("缺少有效响应模型或终稿".into());
                }
                let text = field(&m, "result", 120000)?;
                return emit(json!({"kind":"final","text":text}));
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> Request<'static> {
        Request {
            model: "fixture",
            prompt: "禁止泄露的正文",
            dir: Path::new("/"),
        }
    }
    #[test]
    fn no_prompt_before_permission() {
        let conversation=b"{\"id\":1,\"result\":{}}\n{\"id\":2,\"result\":{\"thread\":{\"id\":\"t\"},\"model\":\"fixture\"}}\n";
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
                claude(request(), &conversation[..], &mut output, deny, emit)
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
}
