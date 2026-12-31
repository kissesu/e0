//! 只有首次设置执行系统 ssh。后续连接、续签和中转升级只使用本机已有的中转身份。
use super::*;
use std::{
    fs::DirBuilder,
    io::{BufRead, BufReader, Write},
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    process::{Child, Command, Stdio},
};

#[derive(Clone)]
pub(super) struct Site {
    pub host: String,
}
impl Site {
    pub fn origin(&self) -> String {
        format!("https://{}", self.host)
    }
}

pub(super) struct Relay {
    child: Child,
    _dir: tempfile::TempDir,
    pub listener: UnixListener,
    pub site: Site,
    pub step: Value,
}
impl Relay {
    pub fn approve(&mut self, digest: &str) -> Result<()> {
        ensure!(
            self.step["state"] == "conflict" && self.step["digest"] == digest,
            "网站配置已变化，请重新核对"
        );
        writeln!(self.child.stdin.as_mut().context("中转已停止")?, "approve")?;
        self.step = json!({"state":"installing"});
        Ok(())
    }

    pub fn start(rt: &Arc<Runtime>, host: &str, login: &str) -> Result<Self> {
        ensure!(!host.is_empty(), "请先连接服务器");
        let dir = rt.store.root.join("phone").join(sha(host));
        crate::environment::managed(&rt.store.root, &dir)?;
        DirBuilder::new().recursive(true).mode(0o700).create(&dir)?;
        let exe = std::env::current_exe()?;
        let helper = if let Some(app) = crate::supervise::packaged(&exe) {
            app.join("Contents/Resources/runtime/e0-relay")
        } else {
            exe.with_file_name("e0-relay")
        };
        #[cfg(test)]
        let helper = rt.phone.helper.lock().unwrap().clone().unwrap_or(helper);
        // 避免路径超过 macOS 的 sockaddr_un 限制。目录仅限本人，宿主不监听 TCP。
        let socket_dir = tempfile::Builder::new()
            .prefix("e0-phone-")
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in(crate::kernel::sandbox::temporary_root())?;
        let path = socket_dir.path().join("http");
        let listener = UnixListener::bind(&path)?;
        let mut command = Command::new(helper);
        command
            .env_clear()
            .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin");
        if !login.is_empty() {
            for name in ["HOME", "USER", "LOGNAME", "SSH_AUTH_SOCK"] {
                if let Some(value) = std::env::var_os(name) {
                    command.env(name, value);
                }
            }
        }
        let mut child = command
            .arg(&path)
            .arg(host)
            .arg(login)
            .current_dir(&dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .context("无法启动手机中转组件")?;
        let id = child.id();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let weak = Arc::downgrade(rt);
        thread::spawn(move || {
            loop {
                let step = lines
                    .next()
                    .and_then(Result::ok)
                    .and_then(|line| serde_json::from_str(&line).ok());
                let Some(rt) = weak.upgrade() else { break };
                let mut state = rt.phone.state.lock().unwrap();
                if state.relay.as_ref().is_none_or(|f| f.child.id() != id) {
                    break;
                }
                let stopped = step.is_none();
                let result = step
                    .context("手机中转组件已停止")
                    .and_then(|step| Phone::advance(&rt, &mut state, step));
                if let Err(e) = result {
                    state.relay = None;
                    state.server = None;
                    state.error = e.to_string();
                    if stopped && rt.store.read(config).is_ok_and(|row| row["enabled"] == 1) {
                        Phone::retry(&rt);
                    }
                    break;
                }
            }
        });
        Ok(Self {
            child,
            _dir: socket_dir,
            listener,
            site: Site {
                host: host.to_owned(),
            },
            step: json!({"state":if login.is_empty(){"connecting"}else{"installing"}}),
        })
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.child.stdin.take();
        for _ in 0..100 {
            if let Ok(Some(_)) = self.child.try_wait() {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
