//! 一个原生客户端对应一条独立管道，在交回会话目录前核对本次派生的工具。
use anyhow::{Context, Result};
use std::{
    path::Path,
    process::{Child, ChildStdin, ChildStdout, Command},
    sync::atomic::{AtomicBool, Ordering},
};

pub(crate) mod commands;
#[cfg(target_os = "macos")]
mod darwin;
#[cfg(target_os = "macos")]
mod tracker;
#[cfg(target_os = "macos")]
pub(super) use tracker::recover;
#[cfg(target_os = "macos")]
pub(crate) use tracker::release_client;
#[cfg(target_os = "macos")]
pub use tracker::verify_released;
#[cfg(not(target_os = "macos"))]
pub(crate) fn release_client(root: &Path, group: &str, _: &str) -> Result<()> {
    verify_released(root, group)
}

#[cfg(not(target_os = "macos"))]
pub(super) fn recover(_: &Path) -> Result<()> {
    Ok(())
}
#[cfg(not(target_os = "macos"))]
pub fn verify_released(_: &Path, _: &str) -> Result<()> {
    anyhow::bail!("当前平台无法核对已分离的原生工具进程")
}

pub(crate) struct Client {
    child: Child,
    route: std::sync::Arc<crate::kernel::egress::Route>,
    #[cfg(target_os = "macos")]
    launch: Option<Vec<darwin::Instance>>,
    pub input: Option<ChildStdin>,
    #[cfg(target_os = "macos")]
    watcher: Option<tracker::Watcher>,
}

impl Client {
    pub(crate) fn pid(&self) -> u32 {
        self.child.id()
    }
    pub(crate) fn ledger(&self) -> Option<&str> {
        #[cfg(target_os = "macos")]
        return self.watcher.as_ref().map(|watcher| watcher.id.as_str());
        #[cfg(not(target_os = "macos"))]
        None
    }

    // 有的 Codex 安装入口是启动器。初始化握手后、配置命令执行器或提交任何输入前
    // 记下实际客户端的进程身份，运行期间不把成员后来派生的工具纳入暂停范围。
    #[cfg(target_os = "macos")]
    pub(super) fn initialized(&mut self) -> Result<()> {
        let Some((client, _)) = darwin::inspect(self.child.id() as i32)? else {
            return Ok(());
        };
        let mut children = darwin::children(client)?;
        let mut i = 0;
        while i < children.len() {
            children.extend(darwin::children(children[i])?);
            i += 1;
        }
        self.launch = Some(children);
        Ok(())
    }

    // 保持原会话和当前回合。Claude 的官方 CLI 由桥接程序直接派生。
    // 不按名称或进程组发信号。每次发送前都由内核核对创建时间和账户。
    pub(crate) fn pause(&self, cancel: &AtomicBool) -> Result<std::time::Duration> {
        use std::time::{Duration, Instant};
        if self.route.allowed() {
            return Ok(Duration::ZERO);
        }
        let start = Instant::now();
        #[cfg(target_os = "macos")]
        let held = {
            let Some((client, parent)) = darwin::inspect(self.child.id() as i32)? else {
                return Ok(Duration::ZERO);
            };
            anyhow::ensure!(parent == std::process::id() as i32, "原生客户端归属已变更");
            client.signal(libc::SIGSTOP)?;
            let mut held = vec![client];
            let children = match &self.launch {
                Some(child) => child.clone(),
                None => darwin::children(client)?,
            };
            for cli in children {
                cli.signal(libc::SIGSTOP)?;
                held.push(cli)
            }
            held
        };
        while !self.route.allowed() {
            anyhow::ensure!(!cancel.load(Ordering::Acquire), "工作已停止");
            std::thread::sleep(Duration::from_millis(100));
        }
        #[cfg(target_os = "macos")]
        for process in held.into_iter().rev() {
            process.signal(libc::SIGCONT)?
        }
        Ok(start.elapsed())
    }

    // 仅后台账号核对持有此标记。直接子进程尚未交给 Drop 回收，不按进程名或进程组清理。
    pub(crate) fn check_probe(&mut self, cancel: &AtomicBool) -> Result<()> {
        if cancel.load(Ordering::Acquire) {
            self.child.kill()?;
            anyhow::bail!("账号核对已取消");
        }
        Ok(())
    }

    pub(crate) fn spawn(
        command: &mut Command,
        home: Option<&Path>,
        provider: &str,
        cancel: Option<&AtomicBool>,
    ) -> Result<(Self, ChildStdout)> {
        let route = crate::kernel::egress::configure(command, provider, cancel)?;
        let mut child = command.spawn()?;
        let mut client = Self {
            route,
            #[cfg(target_os = "macos")]
            launch: None,
            input: child.stdin.take(),
            child,
            #[cfg(target_os = "macos")]
            watcher: None,
        };
        // 归属登记在初始化握手之前完成。未能登记时没有提交任何输入。
        #[cfg(target_os = "macos")]
        {
            client.watcher = tracker::Watcher::start(client.child.id(), home, provider)?;
        }
        #[cfg(not(target_os = "macos"))]
        let _ = (home, provider);
        let stdout = client.child.stdout.take().context("原生客户端输出未连接")?;
        Ok((client, stdout))
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        #[cfg(target_os = "macos")]
        {
            if let Err(error) =
                tracker::Watcher::close(self.watcher.take(), &mut self.child, self.input.take())
            {
                eprintln!(
                    "原生工具退出情况待核对。{}",
                    crate::db::redact(&error.to_string())
                );
            }
            // 即便登记、跟踪或收尾过程出错，也不无限等待。try_wait 未回收的直接子进程
            // 仍由此 Child 独占，不借助组号或失效的父子记录扩大清理范围。
            if matches!(self.child.try_wait(), Ok(None)) {
                if self.child.kill().is_err() {
                    eprintln!("原生客户端停止情况待核对");
                    return;
                }
                for _ in 0..50 {
                    if !matches!(self.child.try_wait(), Ok(None)) {
                        return;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                eprintln!("原生客户端退出回执待核对");
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            self.input.take();
            super::transport::reap(&mut self.child);
        }
    }
}
