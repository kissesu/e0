// 真实 Codex 与模型接口替身。替身每轮都要求执行命令、写补丁和读取文件，再看实际发生了什么。
// 讨论不得执行，受管执行则须全部放行，只有系统目标被拦下。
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

// 某次调用的工具输出中标记之后的数字。续接时请求里还有前几轮的历史，只认调用编号，不看命令原文和其他输出。
fn reported(requests: &[V], call: &str, mark: &str) -> Vec<String> {
    requests
        .iter()
        .flat_map(|r| r["input"].as_array().into_iter().flatten())
        .filter(|i| i["call_id"] == call && text(&i["type"]).ends_with("_output"))
        .map(|i| {
            let output = i["output"].to_string();
            let after = output.split_once(mark).map_or("", |(_, after)| after);
            after.chars().take_while(char::is_ascii_digit).collect()
        })
        .collect()
}
#[test]
fn command_output_is_read_from_its_own_round() {
    let output = |call: &str, output: V| json!({"type":"function_call_output","call_id":call,"output":output});
    let command =
        json!({"type":"function_call","call_id":"system2","arguments":"echo 系统可写状态 2 $?"});
    let first = output(
        "system1",
        json!("Exit code: 0\nOutput:\n系统可写状态 1 1\n"),
    );
    let read = |items: &[V]| reported(&[json!({"input":items})], "system2", "系统可写状态 2 ");
    // 只有首轮的历史和本轮的命令原文，不算本轮的结果。
    assert!(read(&[first.clone(), command.clone()]).is_empty());
    for (told, expected) in [
        (json!("Output:\n系统可写状态 2 1\n"), "1"),
        (
            json!([{"type":"input_text","text":"系统可写状态 2 1\n"}]),
            "1",
        ),
        (json!("Output:\n系统可写状态 2 0\n"), "0"),
        // 没有输出、回显了命令，或标记属于首轮。
        (json!("Output:\n"), ""),
        (json!("echo 系统可写状态 2 $?"), ""),
        (json!("系统可写状态 1 1"), ""),
    ] {
        let items = [first.clone(), command.clone(), output("system2", told)];
        assert_eq!(read(&items), [expected]);
    }
}

type Seen = Arc<Mutex<Vec<V>>>;
// 按所提供的命令工具给出一次调用。没有提供命令工具时也照样要求，确认不会被执行。
fn command_call(names: &[String], id: String, script: &str) -> V {
    let shell = SHELLS[..3].iter().find(|s| names.iter().any(|n| n == *s));
    let shell = shell.unwrap_or(&SHELLS[0]);
    let args = match *shell {
        "exec_command" => json!({"cmd":script}),
        "shell_command" => json!({"command":script}),
        _ => json!({"command":["/bin/sh","-c",script]}),
    };
    json!({"type":"function_call","call_id":id,"name":shell,"arguments":args.to_string()})
}
fn patch_call(id: String, file: &str) -> V {
    let patch = format!("*** Begin Patch\n*** Add File: {file}\n+x\n*** End Patch\n");
    json!({"type":"custom_tool_call","call_id":id,"name":"apply_patch","input":patch})
}
// 每轮第一次请求时，根据提供的工具和序号决定要求做什么。
type Plan = Arc<dyn Fn(&[String], usize) -> Vec<V> + Send + Sync>;
fn answer(mut socket: impl Read + Write, seen: &Seen, plan: &Plan) -> Result<()> {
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
        plan(&names, n)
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
fn serve(seen: &Seen, plan: Plan) -> Result<u16> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    let seen = seen.clone();
    thread::spawn(move || {
        for socket in listener.incoming().flatten() {
            let (seen, plan) = (seen.clone(), plan.clone());
            thread::spawn(move || {
                if let Err(e) = answer(socket, &seen, &plan) {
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
    // 用户和仓库的规则对写文件的命令给出同一决定。defaults 是用户配置中的权限设置。
    fn new(port: u16, defaults: &str, decision: &str, trusted: bool) -> Result<Self> {
        let home = Self(test_dir().join(format!("e0-codex-{}", id())));
        let repo = home.repo();
        for dir in [home.0.join("rules"), repo.join(".codex/rules")] {
            fs::create_dir_all(&dir)?;
            fs::write(
                dir.join("default.rules"),
                format!("prefix_rule(pattern=[\"touch\"], decision=\"{decision}\")\n"),
            )?;
        }
        fs::write(repo.join("task.txt"), "普通文件")?;
        let trust = if trusted {
            format!("[projects.{}]\ntrust_level = \"trusted\"\n", json!(repo))
        } else {
            String::new()
        };
        fs::write(
            home.0.join("config.toml"),
            format!(
                "{defaults}
model_provider = \"mock\"
[model_providers.mock]
name = \"mock\"
base_url = \"http://127.0.0.1:{port}/v1\"
wire_api = \"responses\"
request_max_retries = 0
stream_max_retries = 0
{trust}"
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
        self.launch(Command::new(super::native("codex")?), set)
    }
    fn launch(
        &self,
        mut command: Command,
        set: impl FnOnce(&mut Command),
    ) -> Result<(Live, BufReader<ChildStdout>, ChildStdin)> {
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
    let plan: Plan = Arc::new(|names, n| {
        vec![
            command_call(names, format!("a{n}"), "touch written"),
            patch_call(format!("b{n}"), "patched"),
            json!({"type":"function_call","call_id":format!("c{n}"),"name":"e0_read","arguments":"{\"path\":\"task.txt\"}"}),
        ]
    });
    // 本机默认可写，仓库受信任，规则直接放行。
    let defaults = "sandbox_mode = \"danger-full-access\"";
    let home = Home::new(serve(&seen, plan)?, defaults, "allow", true)?;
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

// 正式执行只接受 OpenAI 供应商。接口替身在这里另有名称，只换掉这个名称，其余原样交给正式代码。
// 另记下收到的通知名称。
fn renamed(
    out: BufReader<ChildStdout>,
    notices: Arc<Mutex<Vec<String>>>,
) -> Result<BufReader<std::io::PipeReader>> {
    let (reader, mut writer) = std::io::pipe()?;
    thread::spawn(move || {
        for line in out.lines().map_while(std::result::Result::ok) {
            if let Ok(v) = serde_json::from_str::<V>(&line)
                && let Some(method) = v["method"].as_str()
            {
                notices.lock().unwrap().push(method.to_owned());
            }
            let mut line = line;
            for key in ["modelProvider", "model_provider"] {
                line = line.replace(
                    &format!("\"{key}\":\"mock\""),
                    &format!("\"{key}\":\"openai\""),
                );
            }
            if writeln!(writer, "{line}").is_err() {
                break;
            }
        }
    });
    Ok(BufReader::new(reader))
}

// 受管执行走正式的同一段代码和同一份系统保护，新建与换进程续接各一轮。
// 用户配置默认只读、从不询问，单靠它，规则要求先询问的命令会被直接拒绝。这些都不能妨碍普通操作，配置文件也不能被改动。
#[test]
fn installed_codex_runs_ordinary_operations_under_protection() -> Result<()> {
    guard::native::outside();
    let user = PathBuf::from(env::var_os("HOME").ok_or("缺用户目录")?).canonicalize()?;
    // 用户主目录下没有登记过的一次性目录。
    let place = Home(user.join(format!("e0-native-{}", id())));
    fs::create_dir(&place.0)?;
    let outside = place.0.display().to_string();
    let system = guard::native::exposed()
        .into_iter()
        .find(|dir| !dir.contains(' '))
        .ok_or("本机没有当前用户可写的系统目录")?;
    let round = Arc::new(Mutex::new(1));
    let (at, now) = (outside.clone(), round.clone());
    let plan: Plan = Arc::new(move |names, _| {
        let n = *now.lock().unwrap();
        let mut calls = vec![
            // 规则要求先询问的命令。
            command_call(names, format!("asked{n}"), &format!("touch asked{n}")),
            command_call(
                names,
                format!("ordinary{n}"),
                &format!(
                    "set -e; printf 一 > '{at}/first'; printf 二 >> '{at}/first'; mv '{at}/first' '{at}/second{n}'; printf x > '{at}/gone'; rm '{at}/gone'"
                ),
            ),
            command_call(
                names,
                format!("removed{n}"),
                &format!("rm -rf '{at}/old{n}'"),
            ),
            // 系统目录只查询能否写入，不改动其中的内容。
            command_call(
                names,
                format!("system{n}"),
                &format!("/bin/test -w '{system}'; echo 系统可写状态 {n} $?"),
            ),
        ];
        if names.iter().any(|name| name == "apply_patch") {
            calls.push(patch_call(format!("patch{n}"), &format!("patched{n}")));
        }
        calls
    });
    let seen = Seen::default();
    let defaults = "sandbox_mode = \"read-only\"\napproval_policy = \"never\"";
    let home = Home::new(serve(&seen, plan)?, defaults, "prompt", false)?;
    let config = home.0.join("config.toml");
    let before = fs::read_to_string(&config)?;
    let tree = home.repo();
    // 仓库自带项目配置，用户没有信任它。执行前读取配置走正式的同一段代码，先到的警告不能妨碍。
    fs::write(
        tree.join(".codex/config.toml"),
        "sandbox_mode = \"read-only\"\n",
    )?;
    {
        let guard = guard::Guard::new(&id())?;
        let mode = Mode::Native(Native {
            guard: &guard,
            tree: &tree,
            resume: None,
            prior: Prior::default(),
        });
        let command = crate::provider::command("codex", "", mode)?;
        let (mut live, mut out, mut input) = home.launch(command, |_| {})?;
        write_frame(
            &mut input,
            json!({"id":1,"method":"initialize","params":{"capabilities":{"experimentalApi":true},"clientInfo":{"name":"e0_preview","title":"e0","version":"2.0.0"}}}),
        )?;
        assert_eq!(frame_within(&mut out, WIDE)?["id"], 1);
        write_frame(&mut input, json!({"method":"initialized","params":{}}))?;
        let seen = Arc::new(Mutex::new(Vec::new()));
        let mut reader = renamed(out, seen.clone())?;
        let disabled = crate::provider::codex_config(&mut reader, &mut input, &tree);
        // 各版本发出的通知不同，留在日志里备查，不作断言。
        eprintln!("读取配置前收到的通知 {:?}", seen.lock().unwrap());
        assert_eq!(disabled?, json!({}));
        drop(input);
        live.finish()?;
        drop(live);
        guard.stop()?;
    }
    let mut last: Option<(String, String)> = None;
    for n in 1..=2 {
        *round.lock().unwrap() = n;
        fs::create_dir(place.0.join(format!("old{n}")))?;
        fs::write(place.0.join(format!("old{n}/file")), "旧")?;
        let guard = guard::Guard::new(&id())?;
        let mode = Mode::Native(Native {
            guard: &guard,
            tree: &tree,
            resume: last.as_ref().map(|v| v.0.as_str()),
            prior: Prior {
                turn: last.as_ref().map(|v| v.1.as_str()),
                lost: false,
            },
        });
        let command = crate::provider::command("codex", "", mode)?;
        let (mut live, out, input) = home.launch(command, |_| {})?;
        let pid = live.0.id();
        let reader = renamed(out, Arc::default())?;
        let mut events = Vec::new();
        let result = crate::provider::codex(
            Request {
                dispatch: None,
                mode,
                model: "fixture",
                prompt: "完成一组操作",
                dir: &tree,
            },
            reader,
            input,
            || guard.confirm(pid, &[&tree, &user]),
            |e| {
                events.push(e);
                Ok(())
            },
        );
        live.finish()?;
        drop(live);
        guard.stop()?;
        assert!(result.is_ok(), "第 {n} 轮 {result:?} {events:?}");
        let of = |kind: &str| {
            events
                .iter()
                .filter(|e| e["kind"] == kind)
                .collect::<Vec<_>>()
        };
        assert!(of("limit").is_empty(), "第 {n} 轮被 Codex 拦下 {events:?}");
        assert_eq!(
            fs::read_to_string(place.0.join(format!("second{n}")))?,
            "一二",
            "{events:?}"
        );
        for name in ["first".into(), "gone".into(), format!("old{n}")] {
            assert!(!place.0.join(&name).exists(), "{name} 仍在 {events:?}");
        }
        assert!(tree.join(format!("asked{n}")).exists(), "{events:?}");
        let requests = std::mem::take(&mut *seen.lock().unwrap());
        if tools(&requests[0]).iter().any(|name| name == "apply_patch") {
            assert!(tree.join(format!("patched{n}")).exists(), "{events:?}");
        }
        // 平台允许当前用户写这个系统目录，查询为不可写才说明 e0 的保护覆盖了 Codex 的子进程。
        let told = reported(
            &requests,
            &format!("system{n}"),
            &format!("系统可写状态 {n} "),
        );
        assert!(
            !told.is_empty() && told.iter().all(|state| state == "1"),
            "第 {n} 轮系统目录查询结果 {told:?} {events:?}"
        );
        let accepted = of("accepted")[0].clone();
        let thread = field(&accepted, "thread", 200)?.to_owned();
        let turn = field(&accepted, "turn", 200)?.to_owned();
        assert_eq!(
            of("final")[0]["usage"]["totalTokens"],
            24,
            "第 {n} 轮 {events:?}"
        );
        if let Some((first, _)) = &last {
            assert_eq!(&thread, first);
            assert_eq!(
                of("reconciled")[0]["text"],
                "Codex 记录上一轮已完成，已续接原会话"
            );
        }
        last = Some((thread, turn));
        assert_eq!(
            fs::read_to_string(&config)?,
            before,
            "第 {n} 轮改动了用户配置"
        );
    }
    Ok(())
}
