//! 一个原生客户端对应一条独立管道，在交回会话目录前核对本次派生的工具。
use anyhow::{Context, Result};
use std::{
    path::Path,
    process::{Child, ChildStdin, ChildStdout, Command},
    sync::atomic::{AtomicBool, Ordering},
};

#[cfg(target_os = "macos")]
mod darwin;
#[cfg(target_os = "macos")]
mod tracker;
#[cfg(target_os = "macos")]
pub(super) use tracker::recover;
#[cfg(target_os = "macos")]
pub use tracker::verify_released;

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
    pub input: Option<ChildStdin>,
    #[cfg(target_os = "macos")]
    watcher: Option<tracker::Watcher>,
}

impl Client {
    // 仅后台账号核对持有此标记。直接子进程尚未交给 Drop 回收，不按进程名或进程组清理。
    pub(crate) fn check_probe(&mut self, cancel: &AtomicBool) -> Result<()> {
        if cancel.load(Ordering::Acquire) {
            self.child.kill()?;
            anyhow::bail!("后台核对已取消");
        }
        Ok(())
    }

    pub(crate) fn spawn(
        command: &mut Command,
        home: Option<&Path>,
        provider: &str,
    ) -> Result<(Self, ChildStdout)> {
        let mut child = command.spawn()?;
        let mut client = Self {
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
