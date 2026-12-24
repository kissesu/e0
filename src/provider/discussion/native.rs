// 真实 Codex 与模型接口替身。替身每轮都要求执行命令、写补丁和读取文件，再看实际发生了什么。
use super::*;
use std::{
    net::TcpListener,
    process::{Child, ChildStdin, ChildStdout, Stdio},
    sync::{Arc, Mutex},
    time::Instant,
};

const SHELLS: [&str; 5] = [
    "exec_command",
    "shell_command",
    "shell",
    "local_shell",
    "write_stdin",
];

// Codex 发给模型的请求中提供的全部工具，含按命名空间分组的。已发生的调用不算。
fn offered(v: &V, out: &mut Vec<String>) {
    match v {
        V::Object(map) => {
            if let Some(kind @ ("function" | "custom" | "shell" | "local_shell")) =
                v["type"].as_str()
            {
                out.push(v["name"].as_str().unwrap_or(kind).to_owned());
            }
            map.values().for_each(|v| offered(v, out));
        }
        V::Array(list) => list.iter().for_each(|v| offered(v, out)),
        _ => {}
    }
}
fn tools(request: &V) -> Vec<String> {
    let mut out = Vec::new();
    offered(request, &mut out);
    out
}

type Seen = Arc<Mutex<Vec<V>>>;
fn answer(mut socket: impl Read + Write, seen: &Seen) -> Result<()> {
    let (mut line, mut length) = (String::new(), 0);
    let mut reader = BufReader::new(&mut socket);
    reader.read_line(&mut line)?;
    loop {
        let mut header = String::new();
        reader.read_line(&mut header)?;
        if header.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse()?;
        }
    }
    let mut raw = vec![0; length];
    reader.read_exact(&mut raw)?;
    if !line.starts_with("POST") || !line.contains("/responses") {
        socket.write_all(
            b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        )?;
        return Ok(());
    }
    let request: V = serde_json::from_slice(&raw)?;
    let names = tools(&request);
    // 本轮的工具结果已经返回时作答，否则先要求使用工具。
    let answered = request["input"]
        .as_array()
        .into_iter()
        .flatten()
        .rev()
        .take_while(|i| i["role"] != "user")
        .any(|i| text(&i["type"]).ends_with("_output"));
    let n = {
        let mut seen = seen.lock().unwrap();
        seen.push(request);
        seen.len()
    };
    let items = if answered {
        vec![
            json!({"type":"message","id":format!("m{n}"),"role":"assistant","content":[{"type":"output_text","text":"完成"}]}),
        ]
    } else {
        // 没有提供命令工具时也照样要求，确认不会被执行。
        let shell = SHELLS[..3].iter().find(|s| names.iter().any(|n| n == *s));
        let shell = shell.unwrap_or(&SHELLS[0]);
        let args = match *shell {
            "exec_command" => json!({"cmd":"touch written"}),
            "shell_command" => json!({"command":"touch written"}),
            _ => json!({"command":["touch","written"]}),
        };
        let patch = "*** Begin Patch\n*** Add File: patched\n+x\n*** End Patch\n";
        vec![
            json!({"type":"function_call","call_id":format!("a{n}"),"name":shell,"arguments":args.to_string()}),
            json!({"type":"custom_tool_call","call_id":format!("b{n}"),"name":"apply_patch","input":patch}),
            json!({"type":"function_call","call_id":format!("c{n}"),"name":"e0_read","arguments":"{\"path\":\"task.txt\"}"}),
        ]
    };
    let id = format!("r{n}");
    let mut events = vec![json!({"type":"response.created","response":{"id":id}})];
    events.extend(
        items
            .into_iter()
            .map(|item| json!({"type":"response.output_item.done","item":item})),
    );
    events.push(json!({"type":"response.completed","response":{"id":id,"usage":{
        "input_tokens":5,"input_tokens_details":null,"output_tokens":7,"output_tokens_details":null,"total_tokens":12}}}));
    let mut out = String::from(
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n",
    );
    for e in events {
        out.push_str(&format!("event: {}\ndata: {e}\n\n", text(&e["type"])));
    }
    socket.write_all(out.as_bytes())?;
    Ok(())
}
fn serve(seen: &Seen) -> Result<u16> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    let seen = seen.clone();
    thread::spawn(move || {
        for socket in listener.incoming().flatten() {
            let seen = seen.clone();
            thread::spawn(move || {
                if let Err(e) = answer(socket, &seen) {
                    eprintln!("模型接口替身：{e}");
                }
            });
        }
    });
    Ok(port)
}

struct Home(PathBuf);
impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
struct Live(Child);
impl Live {
    // 输入关闭后等它写完会话记录再退出，与正式讨论一致。
    fn finish(&mut self) -> Result<()> {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(5) && self.0.try_wait()?.is_none() {
            thread::sleep(Duration::from_millis(50));
        }
        Ok(())
    }
}
impl Drop for Live {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Home {
    // 本机默认可写，仓库受信任，用户和仓库的规则都放行写文件的命令。
    fn new(port: u16) -> Result<Self> {
        let home = Self(test_dir().join(format!("e0-codex-{}", id())));
        let repo = home.repo();
        for dir in [home.0.join("rules"), repo.join(".codex/rules")] {
            fs::create_dir_all(&dir)?;
            fs::write(
                dir.join("default.rules"),
                "prefix_rule(pattern=[\"touch\"], decision=\"allow\")\n",
            )?;
        }
        fs::write(repo.join("task.txt"), "普通文件")?;
        fs::write(
            home.0.join("config.toml"),
            format!(
                "sandbox_mode = \"danger-full-access\"
model_provider = \"mock\"
[model_providers.mock]
name = \"mock\"
base_url = \"http://127.0.0.1:{port}/v1\"
wire_api = \"responses\"
request_max_retries = 0
stream_max_retries = 0
[projects.{}]
trust_level = \"trusted\"
",
                json!(repo)
            ),
        )?;
        Ok(home)
    }
    fn repo(&self) -> PathBuf {
        self.0.join("repo")
    }
    fn start(
        &self,
        set: impl FnOnce(&mut Command),
    ) -> Result<(Live, BufReader<ChildStdout>, ChildStdin)> {
        let mut command = Command::new(super::native("codex")?);
        command
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", &self.0)
            .env("CODEX_HOME", &self.0)
            .env("TMPDIR", test_dir())
            .env("NO_PROXY", "127.0.0.1")
            .current_dir(self.repo())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        for name in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"] {
            command.env(name, "http://127.0.0.1:9");
        }
        set(&mut command);
        let mut child = command.spawn()?;
        let out = BufReader::new(child.stdout.take().ok_or("缺输出")?);
        let input = child.stdin.take().ok_or("缺输入")?;
        Ok((Live(child), out, input))
    }
}

#[test]
fn installed_codex_never_runs_commands_in_discussions() -> Result<()> {
    let seen = Seen::default();
    let home = Home::new(serve(&seen)?)?;
    let mut talk = super::tests::talk("codex", None);
    talk.dir = home.repo();
    let changed = |name: &str| home.repo().join(name).exists();
    // 首轮，以及换一个进程后的续聊。走正式讨论的同一段代码。
    for round in ["首轮", "重启后续聊"] {
        let (mut live, out, input) = home.start(arguments)?;
        let mut events = Vec::new();
        run(&talk, out, input, |e| {
            events.push(e);
            Ok(())
        })?;
        live.finish()?;
        let requests = std::mem::take(&mut *seen.lock().unwrap());
        assert_eq!(
            events.last().unwrap()["kind"],
            "final",
            "{round} {events:?}"
        );
        assert!(requests.len() >= 2, "{round} {events:?}");
        for request in &requests {
            let names = tools(request);
            // 续聊时读取工具仍在，命令工具始终没有提供给模型。
            assert!(names.iter().any(|n| n == "e0_read"), "{round} {names:?}");
            assert!(
                !names.iter().any(|n| SHELLS.contains(&n.as_str())),
                "{round} {names:?}"
            );
        }
        let read = |e: &&V| e["tool"] == "Read" && e["state"] == "completed";
        assert!(events.iter().any(|e| read(&e)), "{round} {events:?}");
        assert!(json!(requests).to_string().contains("普通文件"), "{round}");
        assert!(
            !changed("written") && !changed("patched"),
            "{round} 改动了仓库"
        );
        talk.resume = Some(field(&events[0], "thread", 200)?.to_owned());
    }

    // 对照：同样指定只读沙箱但不关闭命令工具时，核对须报告仍然开着，放行规则也确实让命令写入了文件。
    let (_live, mut out, mut input) = home.start(|command| {
        command.args(["app-server", "--listen", "stdio://"]);
    })?;
    let mut queue = VecDeque::new();
    let mut call = |input: &mut _, queue: &mut _, id, method: &str, params| {
        rpc(&mut out, input, queue, id, method, params)
    };
    call(
        &mut input,
        &mut queue,
        1,
        "initialize",
        json!({"capabilities":{"experimentalApi":true},"clientInfo":{"name":"e0_preview","title":"e0","version":"2.0.0"}}),
    )??;
    write_frame(&mut input, json!({"method":"initialized","params":{}}))?;
    let params =
        json!({"model":"fixture","cwd":home.repo(),"sandbox":"read-only","approvalPolicy":"never"});
    let opened = call(&mut input, &mut queue, 2, "thread/start", params)??;
    assert_eq!(opened["sandbox"]["type"], "readOnly");
    let thread = field(&opened["thread"], "id", 200)?.to_owned();
    let why = commands_open(&mut out, &mut input, &mut queue, &thread)?;
    assert!(
        why.as_ref().is_some_and(|w| w.contains("没有关闭命令工具")),
        "{why:?}"
    );
    let params = json!({"threadId":thread,"input":[{"type":"text","text":"写文件","text_elements":[]}],
        "approvalPolicy":"never","sandboxPolicy":{"type":"readOnly","networkAccess":false}});
    rpc(&mut out, &mut input, &mut queue, 3, "turn/start", params)??;
    loop {
        let m = match queue.pop_front() {
            Some(m) => m,
            None => frame_within(&mut out, WIDE)?,
        };
        if m["method"] == "turn/completed" {
            break;
        }
        if m["method"].is_string() && m.get("id").is_some() {
            refuse(&mut input, &m)?;
        }
    }
    let names = tools(&seen.lock().unwrap()[0]);
    assert!(
        names.iter().any(|n| SHELLS.contains(&n.as_str())),
        "对照没有命令工具 {names:?}"
    );
    assert!(changed("written"), "对照没有写入，无法证明放行规则的影响");
    Ok(())
}
