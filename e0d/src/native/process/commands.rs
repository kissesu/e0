//! 客户端只交来命令文本。执行、计时、回收都在宿主，编排调用与直接调用共用同一个余额。
use crate::{db::*, kernel::sandbox::Sandbox};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    io::{Read, Seek},
    os::unix::process::CommandExt,
    path::PathBuf,
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

const LIMIT: Duration = Duration::from_secs(180);
const ROUND: Duration = Duration::from_secs(900);
const TERMINATED: &str = "命令被终止，长时间检查请用 e0_check";

pub(crate) fn register(tools: &mut Vec<Value>, role: &str) {
    tools.push(json!({"name":"e0_read","description":"只读列出授权目录或查看文本文件。使用绝对路径或工作目录相对路径，start 是起始行。","inputSchema":{"type":"object","additionalProperties":false,"required":["path"],"properties":{"path":{"type":"string"},"start":{"type":"integer","minimum":1}}}}));
    if role != "co" {
        tools.push(json!({"name":"e0_command","description":"在本回合授权的工作目录中执行短命令。单条最多 3 分钟，累计 15 分钟，长检查和截图请用 e0_check。","inputSchema":{"type":"object","additionalProperties":false,"required":["command"],"properties":{"command":{"type":"string"}}}}));
    }
}

pub(crate) struct Commands {
    home: PathBuf,
    provider: String,
    roots: Vec<PathBuf>,
    coordinator: bool,
    remaining: Duration,
    limit: Duration,
}

// 在收回组长前保留它的进程号。即使脚本立即退出，也能安全收掉仍在同一组的后台命令。
fn exited(pid: i32) -> std::io::Result<bool> {
    // SAFETY: pid 是宿主直接启动且尚未 wait 的子进程，info 在系统调用期间可写。
    unsafe {
        let mut info: libc::siginfo_t = std::mem::zeroed();
        if libc::waitid(
            libc::P_PID,
            pid as libc::id_t,
            &mut info,
            libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
        ) < 0
        {
            let error = std::io::Error::last_os_error();
            if error.kind() != std::io::ErrorKind::Interrupted {
                return Err(error);
            }
            return Ok(false);
        }
        Ok(info.si_pid() == pid)
    }
}

impl Commands {
    pub(crate) fn new(req: &crate::native::Request, provider: &str, role: &str) -> Self {
        Self {
            home: req.home.clone(),
            provider: provider.into(),
            coordinator: role == "co",
            roots: std::iter::once(&req.cwd)
                .chain(&req.readable_roots)
                .chain(&req.writable_roots)
                .cloned()
                .collect(),
            remaining: ROUND,
            limit: LIMIT,
        }
    }

    // 环境阻塞或中断后，同一回合的新尝试从宿主最近的命令回执接续。
    pub(crate) fn resume(
        &mut self,
        db: &rusqlite::Connection,
        task: &str,
        job: &str,
    ) -> Result<()> {
        let left: Option<u64> = db.query_row(
            "SELECT min(json_extract(data,'$.remaining_ns')) FROM events
            WHERE task_id=? AND kind='receipt' AND json_extract(data,'$.job_id')=?
              AND json_extract(data,'$.host_tool')='e0_command'",
            [task, job],
            |r| r.get(0),
        )?;
        if let Some(left) = left {
            self.remaining = Duration::from_nanos(left);
        }
        Ok(())
    }

    pub(crate) fn remaining_ns(&self) -> u64 {
        self.remaining.as_nanos() as u64
    }

    pub(crate) fn read(
        &self,
        sandbox: &Sandbox,
        args: &Value,
        cancel: &AtomicBool,
    ) -> Result<Value> {
        let path = sandbox.cwd.join(required(args, "path")?).canonicalize()?;
        ensure!(
            self.roots.iter().any(|r| path.starts_with(r)),
            "只能读取本回合授权的文件"
        );
        let mut cmd = sandbox.command();
        if path.is_dir() {
            cmd.args(["/bin/ls", "-1A"]);
        } else {
            ensure!(path.is_file(), "只读普通文件或目录");
            let line = args
                .get("start")
                .map_or(Some(1), Value::as_u64)
                .filter(|n| *n > 0 && *n < i32::MAX as u64)
                .context("起始行无效")?;
            cmd.args([
                "/usr/bin/sed",
                "-n",
                &format!("{line},{}p;{}q", line + 199, line + 199),
            ]);
        }
        cmd.arg(&path);
        let (code, text) = self.execute(cmd, cancel, LIMIT)?;
        ensure!(code == 0, "读取失败，{text}");
        Ok(json!({"path":path,"text":text}))
    }

    pub(crate) fn run(
        &mut self,
        sandbox: &Sandbox,
        command: &str,
        cancel: &AtomicBool,
    ) -> Result<Value> {
        ensure!(
            !self.coordinator,
            "协调者不能执行命令，请用 e0_read 或 e0_check"
        );
        ensure!(
            !self.remaining.is_zero(),
            "本回合命令累计已达 15 分钟，长时间检查请用 e0_check"
        );
        ensure!(
            !command.trim().is_empty() && !command.contains('\0'),
            "无效的命令"
        );
        let mut cmd = sandbox.command();
        cmd.args(["/bin/zsh", "-fc", command]);
        let started = Instant::now();
        let result = self.execute(cmd, cancel, self.limit.min(self.remaining));
        let elapsed = started.elapsed();
        self.remaining = self.remaining.saturating_sub(elapsed);
        let (code, text) = result?;
        Ok(
            json!({"type":"commandExecution","command":command,"cwd":sandbox.cwd,"exitCode":code,
            "aggregatedOutput":text,"durationMs":elapsed.as_millis(),"status":if code==0{"completed"}else{"failed"}}),
        )
    }

    fn execute(
        &self,
        mut cmd: Command,
        cancel: &AtomicBool,
        timeout: Duration,
    ) -> Result<(i32, String)> {
        ensure!(!cancel.load(Ordering::Acquire), "工作已停止");
        let mut log = tempfile::tempfile()?;
        cmd.process_group(0)
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log.try_clone()?);
        let start = Instant::now();
        let mut child = cmd.spawn()?;
        let group = child.id() as i32;
        // 只杀本次命令组。另建会话的子进程由已有的内核进程树登记按创建时间核对回收。
        #[cfg(target_os = "macos")]
        let watcher = super::tracker::Watcher::start(child.id(), Some(&self.home), &self.provider);
        let completed = loop {
            match exited(group) {
                Ok(true) => break Ok(true),
                Err(error) => break Err(error),
                Ok(false) => {}
            }
            #[cfg(target_os = "macos")]
            if watcher.is_err() {
                break Ok(false);
            }
            if start.elapsed() >= timeout || cancel.load(Ordering::Acquire) {
                break Ok(false);
            }
            std::thread::sleep(
                Duration::from_millis(10).min(timeout.saturating_sub(start.elapsed())),
            );
        };
        // SAFETY: 本次命令独占该组，组长尚未被回收，进程号不能被复用。
        unsafe {
            libc::killpg(group, libc::SIGKILL);
        }
        let status = child.wait()?;
        #[cfg(target_os = "macos")]
        match watcher {
            Ok(watcher) => super::tracker::Watcher::close(watcher, &mut child, None)?,
            Err(error) if !matches!(completed, Ok(true)) => return Err(error),
            Err(_) => {} // 短命令可能先于登记结束。
        }
        ensure!(!cancel.load(Ordering::Acquire), "工作已停止");
        if !completed? {
            return Ok((124, TERMINATED.into()));
        }
        log.rewind()?;
        let mut buf = Vec::new();
        log.take(64 * 1024).read_to_end(&mut buf)?;
        let n = std::str::from_utf8(&buf).map_or_else(|e| e.valid_up_to(), str::len);
        Ok((
            status.code().unwrap_or(1),
            redact(std::str::from_utf8(&buf[..n])?),
        ))
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    fn fixture() -> Result<(tempfile::TempDir, crate::native::Request, Sandbox)> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let req = crate::native::Request {
            home: root.join("native/codex/core/en-1"),
            cwd: root.join("work"),
            deny_roots: vec![root],
            ..Default::default()
        };
        std::fs::create_dir_all(&req.home)?;
        std::fs::create_dir(&req.cwd)?;
        let sandbox = Sandbox::member(&req, false)?;
        Ok((dir, req, sandbox))
    }
    #[test]
    #[cfg_attr(e0_replay_tests, ignore = "需要在外层独立验证命令沙箱")]
    fn timeout_kills_children_and_preserves_the_turn() -> Result<()> {
        let (_dir, req, sandbox) = fixture()?;
        let mut c = Commands::new(&req, "codex", "en");
        let cancel = AtomicBool::new(false);
        assert_eq!((c.limit.as_secs(), c.remaining.as_secs()), (180, 900));
        c.limit = Duration::from_millis(550);
        let result = c.run(&sandbox, "sleep 300 & echo $! > pid; wait", &cancel)?;
        assert_eq!(result["exitCode"], 124);
        assert_eq!(result["aggregatedOutput"], TERMINATED);
        let pid = std::fs::read_to_string(req.cwd.join("pid"))?
            .trim()
            .parse::<i32>()?;
        assert!(super::super::darwin::inspect(pid)?.is_none());
        assert_eq!(
            c.run(&sandbox, "printf 继续", &cancel)?["aggregatedOutput"],
            "继续"
        );
        c.remaining = Duration::from_millis(300);
        assert_eq!(
            c.run(&sandbox, "/bin/sh -c 'sleep 300'", &cancel)?["exitCode"],
            124
        );
        assert!(
            c.run(&sandbox, "true", &cancel)
                .unwrap_err()
                .to_string()
                .contains("15 分钟")
        );
        Ok(())
    }
    #[test]
    #[cfg_attr(e0_replay_tests, ignore = "需要在外层独立验证命令沙箱")]
    fn reissued_attempt_keeps_its_budget_but_the_next_job_does_not() -> Result<()> {
        let (dir, req, sandbox) = fixture()?;
        let store = Store::create(&dir.path().join("data"))?;
        let mut previous = Commands::new(&req, "codex", "en");
        previous.remaining = Duration::from_millis(300);
        let cancel = AtomicBool::new(false);
        for _ in 0..2 {
            store.write(|db|{
                event(db,"receipt","任务","en-1",json!({"job_id":"相同回合","host_tool":"e0_command","remaining_ns":previous.remaining_ns()}))?;
                Ok(())
            })?;
            let mut next = Commands::new(&req, "codex", "en");
            store.read(|db| next.resume(db, "任务", "相同回合"))?;
            assert_eq!(next.remaining, previous.remaining);
            if next.remaining.is_zero() {
                assert!(next.run(&sandbox, "true", &cancel).is_err());
            } else {
                assert_eq!(next.run(&sandbox, "sleep 8", &cancel)?["exitCode"], 124);
            }
            previous = next;
        }
        let mut other = Commands::new(&req, "codex", "en");
        store.read(|db| other.resume(db, "任务", "另一个回合"))?;
        assert_eq!(other.remaining, ROUND);
        Ok(())
    }

    #[test]
    #[cfg_attr(e0_replay_tests, ignore = "需要在外层独立验证命令沙箱")]
    fn timeout_reclaims_a_child_in_its_own_process_group() -> Result<()> {
        let (_dir, req, sandbox) = fixture()?;
        let mut c = Commands::new(&req, "codex", "en");
        c.limit = Duration::from_millis(1200);
        let script = r#"/usr/bin/perl -MPOSIX -e 'POSIX::setsid()>=0 or die; open F,">独立组" or die; print F "$$"; close F; sleep 8' & wait"#;
        let result = c.run(&sandbox, script, &AtomicBool::new(false))?;
        assert_eq!(result["exitCode"], 124, "{result}");
        let pid = std::fs::read_to_string(req.cwd.join("独立组"))?.parse::<i32>()?;
        assert!(super::super::darwin::inspect(pid)?.is_none());
        super::super::verify_released(req.deny_roots[0].as_path(), "core")?;
        Ok(())
    }
    #[test]
    #[cfg_attr(e0_replay_tests, ignore = "需要在外层独立验证命令沙箱")]
    fn background_command_cannot_outlive_the_shell() -> Result<()> {
        let (_dir, req, sandbox) = fixture()?;
        let mut c = Commands::new(&req, "codex", "en");
        let cancel = AtomicBool::new(false);
        let result = c.run(&sandbox, "sleep 8 & echo $! > detached; exit 9", &cancel)?;
        assert_eq!(result["exitCode"], 9);
        let pid = std::fs::read_to_string(req.cwd.join("detached"))?
            .trim()
            .parse::<i32>()?;
        for _ in 0..50 {
            if super::super::darwin::inspect(pid)?.is_none() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        anyhow::bail!("命令结束后仍有后台进程")
    }
    #[test]
    #[cfg_attr(e0_replay_tests, ignore = "需要在外层独立验证命令沙箱")]
    fn coordinator_can_only_read_authorized_code() -> Result<()> {
        let (_dir, req, sandbox) = fixture()?;
        let mut c = Commands::new(&req, "claude", "co");
        let mut tools = vec![];
        register(&mut tools, "co");
        assert!(!tools.iter().any(|t| t["name"] == "e0_command"));
        let cancel = AtomicBool::new(false);
        assert!(c.run(&sandbox, "true", &cancel).is_err());
        std::fs::write(req.cwd.join("源文件"), "第一行\n第二行")?;
        assert_eq!(
            c.read(&sandbox, &json!({"path":"源文件","start":2}), &cancel)?["text"],
            "第二行"
        );
        assert!(c.read(&sandbox, &json!({"path":".."}), &cancel).is_err());
        Ok(())
    }
}
