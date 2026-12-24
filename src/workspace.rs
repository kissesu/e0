pub mod repository;
use super::*;
pub mod managed;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
#[derive(Debug)]
pub struct Uncertain(&'static str);
impl std::fmt::Display for Uncertain {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}
impl std::error::Error for Uncertain {}

#[cfg(test)]
thread_local! { pub(super) static GIT_CALLS: std::cell::Cell<usize> = const {std::cell::Cell::new(0)}; }
pub(crate) fn git(dir: &Path, args: &[&str]) -> Result<String> {
    git_within(dir, args, Duration::from_secs(10))
}
// 命令行参数优先于仓库配置。联网、钩子、监视、凭据和签名程序一律停用。
pub(crate) fn git_within(dir: &Path, args: &[&str], limit: Duration) -> Result<String> {
    Ok(git_raw(dir, args, limit)?.trim().to_owned())
}
// 保留首尾空白，供检查差异内容使用。
pub(crate) fn git_raw(dir: &Path, args: &[&str], limit: Duration) -> Result<String> {
    #[cfg(test)]
    GIT_CALLS.set(GIT_CALLS.get() + 1);
    let mut child = Command::new("/usr/bin/git")
        .process_group(0)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("HOME", "/var/empty")
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "user.name=e0",
            "-c",
            "user.email=preview@localhost",
            "-c",
            "protocol.allow=never",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "credential.helper=",
            "-c",
            "commit.gpgSign=false",
            "-c",
            "submodule.recurse=false",
        ])
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    // 真实仓库的输出可能超过管道容量，边运行边读取，避免 Git 写满后停住。
    let mut pipe = child.stdout.take().ok_or("缺少 Git 输出")?;
    let output = thread::spawn(move || {
        let mut raw = Vec::new();
        pipe.read_to_end(&mut raw).map(|_| raw)
    });
    let group = child.id() as i32;
    let start = std::time::Instant::now();
    let status = loop {
        if let Some(status) = child
            .try_wait()
            .map_err(|_| Uncertain("无法确认 Git 退出"))?
        {
            break status;
        }
        if start.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Uncertain("Git 超时，已保留现场").into());
        }
        thread::sleep(Duration::from_millis(8));
    };
    confirm_group_exit(|| {
        // 只探测本次创建的组，不向可能复用的 PID 发送终止信号。
        if unsafe { libc::kill(-group, 0) } == 0 {
            Ok(())
        } else {
            Err(std::io::Error::last_os_error())
        }
    })?;
    let raw = output.join().map_err(|_| "读取 Git 输出失败")??;
    if !status.success() {
        return Err(format!("Git {} 未成功，已保留现场", args[0]).into());
    }
    Ok(String::from_utf8(raw)?)
}
fn confirm_group_exit(mut probe: impl FnMut() -> std::io::Result<()>) -> Result<()> {
    // 主进程回收后，辅助进程可能仍在退出。仅组仍存在时短暂等待。
    for attempt in 0..=25 {
        match probe() {
            Err(e) if e.raw_os_error() == Some(libc::ESRCH) => return Ok(()),
            Ok(()) if attempt < 25 => thread::sleep(Duration::from_millis(8)),
            _ => break,
        }
    }
    Err(Uncertain("无法确认 Git 进程组退出").into())
}

pub(crate) fn clean(dir: &Path) -> Result<()> {
    if dir.is_symlink()
        || !git(
            dir,
            &[
                "status",
                "--porcelain",
                "--ignored",
                "--untracked-files=all",
            ],
        )?
        .is_empty()
    {
        return Err("存在独有内容或目录变化，保留工作区".into());
    }
    Ok(())
}
// 依赖目录等被忽略的文件不进入候选，复核和合入时不要求清空。回收仍逐项核对。
pub(crate) fn settled(dir: &Path) -> Result<()> {
    if dir.is_symlink()
        || !git(dir, &["status", "--porcelain", "--untracked-files=all"])?.is_empty()
    {
        return Err("工作树有尚未归集的改动".into());
    }
    Ok(())
}
pub fn free(root: &Path) -> Result<i64> {
    let mut st = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    let path = std::ffi::CString::new(root.as_os_str().as_encoded_bytes())?;
    if unsafe { libc::statvfs(path.as_ptr(), st.as_mut_ptr()) } != 0 {
        return Err("无法确认可用磁盘空间".into());
    }
    let st = unsafe { st.assume_init() };
    Ok((st.f_bavail as i64).saturating_mul(st.f_frsize as i64))
}
pub(crate) fn creation_for(owned: &Path, names: &[&str]) -> Result<String> {
    let mut keys = Vec::new();
    for &name in names {
        let m = fs::symlink_metadata(owned.join(name))?;
        if m.is_symlink()
            || (if matches!(name, "owner" | "worker/.git") {
                !m.is_file()
            } else {
                !m.is_dir()
            })
        {
            return Err("工作区归属不明".into());
        }
        keys.push((m.dev(), m.ino()));
    }
    Ok(hash(serde_json::to_vec(&(
        keys,
        fs::read(owned.join("worker/.git"))?,
    ))?))
}

fn write_new(path: PathBuf, value: &str) -> Result<()> {
    let mut file = fs::File::create_new(path)?;
    file.write_all(value.as_bytes())?;
    file.sync_all()?;
    Ok(())
}

// 最后一个 Git 进程组退出后才落盘，重启只接受这次派发的凭证。
// 仅读取核验过归属的普通引用文件。分支已打包或目录变化时不推断实际结果。
pub fn inspect_mainline(root: &Path, j: &flow::Job) -> &'static str {
    let owned = root.join(&j.a);
    let binding = &j.repository;
    let Ok(path) = field(binding, "path", 1024) else {
        return "无法核对";
    };
    if !repository::identity(&owned).is_ok_and(|c| c == j.creation)
        || !repository::exclusive(root, path).is_ok_and(|v| v["key"] == binding["key"])
    {
        return "无法核对";
    }
    let repo = Path::new(path).join(".git");
    if uuid::Uuid::parse_str(&j.a).is_err()
        || !fs::read_to_string(owned.join("owner")).is_ok_and(|v| v == j.a)
        || ["refs", "refs/heads"]
            .iter()
            .any(|p| repo.join(p).is_symlink())
    {
        return "无法核对";
    }
    let read = |name: &str| {
        let path = repo.join(name);
        let meta = fs::symlink_metadata(&path).ok()?;
        if !meta.is_file() || meta.len() > 128 {
            return None;
        }
        Some(fs::read_to_string(path).ok()?.trim().to_owned())
    };
    if read("HEAD").as_deref() != Some("ref: refs/heads/main") {
        return "无法核对";
    }
    match read("refs/heads/main") {
        Some(v) if v == j.head => "指向候选",
        Some(v) if v == j.base => "仍在原基线",
        Some(_) => "主线已变化",
        None => "无法核对",
    }
}
pub fn completed(root: &Path, j: &flow::Job, writer: &str) -> bool {
    let owned = root.join(&j.a);
    uuid::Uuid::parse_str(&j.a).is_ok()
        && !owned.is_symlink()
        && repository::identity(&owned).is_ok_and(|c| c == j.creation)
        && !owned.join("completed").is_symlink()
        && !owned.join("proof").is_symlink()
        && fs::read_to_string(owned.join("completed")).is_ok_and(|s| s == writer)
        && fs::read_to_string(owned.join("proof")).is_ok_and(|s| s == j.head)
}
pub const SPACE: &str = "磁盘可用空间不足，已停止写入。请清理空间后重试";
#[derive(Debug)]
pub struct Prerequisite(String);
impl std::fmt::Display for Prerequisite {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "前置复验未通过 · {}。恢复现场后在原卡重试", self.0)
    }
}
impl std::error::Error for Prerequisite {}

// 逐项核对前置任务的交付仍在当前主线上。
fn recheck(root: &Path, db: &Db, j: &flow::Job) -> Result<()> {
    for (attempt, target) in flow::prerequisites(db, j)? {
        uuid::Uuid::parse_str(&attempt)?;
        let owned = root.join(&attempt);
        if !db
            .prepare("select 1 from candidate where attempt_id=? and policy_id='ordinary'")?
            .exists([&attempt])?
        {
            return Err("前置是旧版布局样例，没有写入项目仓库。请重开前置任务后交付".into());
        }
        let binding = repository::binding(db, &j.p)?.ok_or("前置仓库缺失")?;
        let repo = Path::new(field(&binding, "path", 1024)?);
        if repository::exclusive(root, field(&binding, "path", 1024)?)? != binding
            || fs::read_to_string(owned.join("proof"))? != target
            || git(repo, &["merge-base", "--is-ancestor", &target, "HEAD"]).is_err()
        {
            return Err("前置交付已偏离主线".into());
        }
    }
    Ok(())
}

fn check_operations(common: &Path, admin: &Path) -> Result<()> {
    for dir in [common, admin] {
        for name in [
            "MERGE_HEAD",
            "CHERRY_PICK_HEAD",
            "REVERT_HEAD",
            "rebase-merge",
            "rebase-apply",
            "sequencer",
            "index.lock",
            "BISECT_START",
        ] {
            let path = dir.join(name);
            if path.try_exists()? || path.is_symlink() {
                return Err("冲突或操作未结束，处理后请重新检查".into());
            }
        }
    }
    Ok(())
}
pub fn run(root: &Path, j: &flow::Job, recovery: bool) -> Result<V> {
    uuid::Uuid::parse_str(&j.a)?;
    if recovery && j.stage != "merge" || !recovery && j.writer.is_empty() {
        return Err("缺少本轮派发凭证".into());
    }
    let db = Db::open_with_flags(
        root.join("business.db"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?;
    db.busy_timeout(Duration::from_millis(200))?;
    db.execute_batch(include_str!("../schema/delivery.sql"))?;
    if matches!(j.stage.as_str(), "prepare" | "merge") {
        recheck(root, &db, j).map_err(|e| Prerequisite(e.to_string()))?;
    }
    let check = || -> Result<()> {
        if !recovery && free(root)? < flow::FLOOR + flow::COST {
            return Err(SPACE.into());
        }
        j.check(&db)
    };
    check()?;
    if j.stage == "prepare" {
        repository::prepare(root, j, check)
    } else {
        repository::deliver(root, j, recovery, check)
    }
}

#[test]
fn i2_group_exit() -> Result<()> {
    let mut probes = 0;
    confirm_group_exit(|| {
        probes += 1;
        if probes < 3 {
            Ok(())
        } else {
            Err(std::io::Error::from_raw_os_error(libc::ESRCH))
        }
    })?;
    assert_eq!(probes, 3);
    assert!(confirm_group_exit(|| Ok(())).unwrap_err().is::<Uncertain>());
    let mut denied = 0;
    assert!(
        confirm_group_exit(|| {
            denied += 1;
            Err(std::io::Error::from_raw_os_error(libc::EPERM))
        })
        .unwrap_err()
        .is::<Uncertain>()
    );
    assert_eq!(denied, 1);
    Ok(())
}
