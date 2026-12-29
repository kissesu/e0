//! 只运行同包的 tsnet 组件。它独占自己的状态目录，标准输入随 e0d 一起关闭。
use super::*;
use serde::Deserialize;
use std::{
    fs::DirBuilder,
    io::{BufRead, BufReader},
    os::unix::fs::DirBuilderExt,
    process::{Child, Command, Stdio},
};

#[derive(Clone)]
pub(super) struct Site {
    pub host: String,
    pub local: u16,
}
impl Site {
    pub fn origin(&self) -> String {
        format!("https://{}", self.host)
    }
}

#[derive(Deserialize)]
#[serde(tag = "state", rename_all = "lowercase")]
pub(super) enum Step {
    Connecting,
    Login { url: String },
    Approval,
    Funnel { url: String },
    Ready { host: String },
    Renamed,
    Error,
}

pub(super) struct Funnel {
    child: Child,
    pub listener: TcpListener,
    pub step: Step,
}
impl Funnel {
    pub fn setup(&self) -> Option<&'static str> {
        match self.step {
            Step::Login { .. } => Some("login"),
            Step::Funnel { .. } => Some("funnel"),
            Step::Approval => Some("approval"),
            Step::Connecting => Some("connecting"),
            _ => None,
        }
    }

    pub fn start(rt: &Arc<Runtime>, port: u16) -> Result<Self> {
        let dir = rt.store.root.join("tsnet");
        crate::environment::managed(&rt.store.root, &dir)?;
        DirBuilder::new().recursive(true).mode(0o700).create(&dir)?;
        let exe = std::env::current_exe()?;
        let helper = if let Some(app) = crate::supervise::packaged(&exe) {
            app.join("Contents/Resources/runtime/e0-funnel")
        } else {
            exe.with_file_name("e0-funnel")
        };
        #[cfg(test)]
        let helper = rt.phone.helper.lock().unwrap().clone().unwrap_or(helper);
        let listener = TcpListener::bind(("127.0.0.1", port))
            .context("手机访问的本机端口无法监听，请检查占用情况")?;
        let mut child = Command::new(helper)
            .arg(listener.local_addr()?.port().to_string())
            .env_clear()
            .env("HOME", &dir)
            .current_dir(&dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .context("无法启动 e0 自带的 Tailscale 组件")?;
        let id = child.id();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let weak = Arc::downgrade(rt);
        thread::spawn(move || {
            loop {
                let step = lines
                    .next()
                    .and_then(Result::ok)
                    .and_then(|line| serde_json::from_str(&line).ok())
                    .unwrap_or(Step::Error);
                let Some(rt) = weak.upgrade() else { break };
                let mut state = rt.phone.state.lock().unwrap();
                if state.funnel.as_ref().is_none_or(|f| f.child.id() != id) {
                    break;
                }
                if let Err(e) = Phone::advance(&rt, &mut state, step) {
                    state.funnel = None;
                    state.server = None;
                    state.error = e.to_string();
                    if rt.store.read(config).is_ok_and(|row| row["enabled"] == 1) {
                        Phone::retry(&rt);
                    }
                    break;
                }
            }
        });
        Ok(Self {
            child,
            listener,
            step: Step::Connecting,
        })
    }
}

impl Drop for Funnel {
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
