// 登录与模型任务分开。官方程序保管身份，只有本人确认后才会打开浏览器。
use super::*;
use std::os::unix::fs::DirBuilderExt;

pub struct Login {
    project: V,
    ticket: V,
    stop: mpsc::Sender<()>,
    worker: thread::JoinHandle<()>,
}

impl Login {
    pub fn start(
        active: &mut Option<Self>,
        root: &Path,
        socket: UnixStream,
        v: &V,
        replies: Reply,
    ) {
        if active.as_ref().is_some_and(|job| !job.worker.is_finished()) {
            let _ = replies.try_send((
                socket,
                json!({"ok":false,"error":"已有登录请求，请先取消或等待完成"}),
            ));
            return;
        }
        let (stop, rx) = mpsc::channel();
        let dir = root.to_owned();
        let worker = thread::spawn(move || {
            let result = sign_in(&dir, &rx);
            let reply = match result {
                Ok(value) => json!({"ok":true,"data":value}),
                Err(_) => {
                    json!({"ok":false,"error":"登录未完成。请检查 Codex 安装、钥匙串和浏览器授权后重新查询。"})
                }
            };
            let _ = replies.try_send((socket, reply));
        });
        *active = Some(Self {
            project: v["project"].clone(),
            ticket: v["body"]["ticket"].clone(),
            stop,
            worker,
        });
    }
    pub fn cancel(&self, v: &V) {
        if self.project == v["project"] && self.ticket == v["body"]["ticket"] {
            let _ = self.stop.send(());
        }
    }
    pub fn shutdown(self) {
        drop(self.stop);
        let _ = self.worker.join();
    }
}

pub fn app_program(root: &Path) -> Result<Command> {
    let mut command = program("codex")?;
    configure(&mut command, root)?;
    Ok(command)
}
pub(super) fn configure(command: &mut Command, root: &Path) -> Result<()> {
    let dir = root.join("codex-account");
    if let Err(e) = fs::DirBuilder::new().mode(0o700).create(&dir)
        && e.kind() != std::io::ErrorKind::AlreadyExists
    {
        return Err(e.into());
    }
    let m = dir.symlink_metadata()?;
    if !m.is_dir() || m.uid() != unsafe { libc::geteuid() } || m.permissions().mode() & 0o077 != 0 {
        return Err("账号目录不安全".into());
    }
    command.env("CODEX_HOME", &dir).env("HOME", &dir).args([
        "-c",
        "cli_auth_credentials_store=\"keyring\"",
        "-c",
        "forced_login_method=\"chatgpt\"",
        // 不在账号目录里安装 Codex 自带技能，派发前会核对该目录没有多余内容。
        "-c",
        "skills.bundled.enabled=false",
    ]);
    Ok(())
}

fn open_official(url: &str) -> Result<()> {
    let query = url
        .strip_prefix("https://auth.openai.com/oauth/authorize?")
        .ok_or("非官方登录地址")?;
    if url.len() > 8192
        || query.is_empty()
        || !query
            .bytes()
            .all(|b| b.is_ascii_graphic() && !matches!(b, b'#' | b'\\'))
    {
        return Err("登录地址异常".into());
    }
    let mut callback = None;
    let mut state = None;
    for param in query.split('&') {
        let (name, value) = param.split_once('=').ok_or("授权参数缺失")?;
        if !name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
        {
            return Err("授权参数异常".into());
        }
        match name {
            "state" if state.replace(value).is_some() => return Err("重复授权标识".into()),
            "redirect_uri" if callback.replace(value).is_some() => {
                return Err("重复回调地址".into());
            }
            _ => {}
        }
    }
    let callback = callback
        .unwrap_or_default()
        .to_ascii_lowercase()
        .replace("%3a", ":")
        .replace("%2f", "/");
    let port = callback
        .strip_prefix("http://127.0.0.1:")
        .or_else(|| callback.strip_prefix("http://localhost:"))
        .and_then(|s| s.strip_suffix("/auth/callback"))
        .and_then(|s| s.parse::<u16>().ok());
    if state.unwrap_or_default().is_empty() || port.unwrap_or_default() == 0 {
        return Err("登录回调必须返回本机".into());
    }
    // 仅预览版允许打开浏览器，隔离模式只跑协议夹具。
    if !cfg!(test)
        && env::args().nth(2).as_deref() == Some("--preview")
        && !Command::new("/usr/bin/open")
            .arg(url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()?
            .success()
    {
        return Err("无法打开浏览器".into());
    }
    Ok(())
}

fn save_pin(root: &Path, value: &str) -> Result<()> {
    let file = root.join(id());
    fs::File::create_new(&file)?.write_all(value.as_bytes())?;
    fs::rename(file, root.join("codex-identity"))?;
    Ok(())
}
pub(crate) fn sign_in(root: &Path, stop: &mpsc::Receiver<()>) -> Result<V> {
    // 换号一开始即撤销旧绑定。取消或失败须由本人重新登录。
    save_pin(root, "")?;
    let mut child = app_program(root)?
        .process_group(0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut input = child.stdin.take().unwrap();
    let output = child.stdout.take().unwrap();
    let (tx, rx) = mpsc::sync_channel(8);
    let reader = thread::spawn(move || {
        let mut lines = BufReader::new(output.take(LIMIT));
        while let Ok(v) = provider::frame(&mut lines) {
            if tx.send(v).is_err() {
                break;
            }
        }
    });
    let mut login = None;
    let result = authorize(&mut input, &rx, stop, &mut login);
    if result.is_err()
        && let Some(key) = login
    {
        let _ = provider::write_frame(
            &mut input,
            json!({"id":id(),"method":"account/login/cancel","params":{"loginId":key}}),
        );
        let _ = rx.recv_timeout(Duration::from_millis(200));
    }
    drop(input);
    drop(rx);
    unsafe {
        libc::kill(-(child.id() as i32), libc::SIGKILL);
    }
    child.wait()?;
    let _ = reader.join();
    result?;
    // 从另一个进程重新查询，避免把一次回调当作可持久使用的身份。
    let (_guard, abort) = mpsc::channel();
    let (tx, rx) = mpsc::channel();
    let status = run_query(
        app_program(root)?,
        true,
        abort,
        Instant::now() + Duration::from_secs(4),
        Some(tx),
    )?;
    if status["login"] != true || stop.try_recv() != Err(mpsc::TryRecvError::Empty) {
        return Err("尚未核实登录".into());
    }
    save_pin(root, &rx.try_recv()?)?;
    Ok(status)
}

fn authorize(
    input: &mut impl Write,
    rx: &mpsc::Receiver<V>,
    stop: &mpsc::Receiver<()>,
    login: &mut Option<String>,
) -> Result<()> {
    let mut deadline = Instant::now() + Duration::from_secs(8);
    let next = |deadline: Instant| -> Result<V> {
        while Instant::now() < deadline && stop.try_recv() == Err(mpsc::TryRecvError::Empty) {
            match rx.recv_timeout(Duration::from_millis(40)) {
                Ok(v) => return Ok(v),
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                _ => break,
            }
        }
        Err("登录已取消、超时或连接中断".into())
    };
    let mut request = |method: &str, params: V| -> Result<V> {
        let key = id();
        provider::write_frame(input, json!({"method":method,"id":key,"params":params}))?;
        let v = response(|| next(deadline))?;
        if v["id"] != key
            || v.get("method").is_some()
            || v.get("error").is_some()
            || !v["result"].is_object()
        {
            return Err("登录响应不匹配".into());
        }
        if method == "initialize" {
            provider::write_frame(input, json!({"method":"initialized","params":{}}))?;
        }
        Ok(v["result"].clone())
    };
    check_init(&request("initialize", init_params())?)?;
    let start = request("account/login/start", json!({"type":"chatgpt"}))?;
    if start["type"] != "chatgpt" {
        return Err("登录方式错误".into());
    }
    let key = field(&start, "loginId", 128)?;
    *login = Some(key.to_owned());
    if stop.try_recv() != Err(mpsc::TryRecvError::Empty) {
        return Err("已取消".into());
    }
    open_official(start["authUrl"].as_str().ok_or("缺少登录地址")?)?;
    deadline = Instant::now() + Duration::from_secs(120);
    loop {
        let event = next(deadline)?;
        if event.get("id").is_some()
            || event.get("error").is_some()
            || event.get("result").is_some()
        {
            return Err("通知异常".into());
        }
        if event["method"] != "account/login/completed" || event["params"]["loginId"] != key {
            continue;
        }
        if event["params"]["success"] != true || !event["params"]["error"].is_null() {
            return Err("未完成授权".into());
        }
        *login = None;
        return Ok(());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_local_callbacks() {
        let url = "https://auth.openai.com/oauth/authorize?state=x&redirect_uri=http%3A%2F%2F127.0.0.1%3A1455%2Fauth%2Fcallback";
        assert!(open_official(url).is_ok());
        for bad in [
            url.replace("127.0.0.1", "example.com"),
            url.replace("https:", "http:"),
            url.replace("state=x", "state="),
            format!("{url}&redirect_uri=x"),
            format!("{url}&%72edirect_uri=x"),
            url.replace("openai.com", "openai.com@evil.example"),
        ] {
            assert!(open_official(&bad).is_err())
        }
    }
}
