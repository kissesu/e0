// 预览执行器只允许操作内核新建的连线布局样例。没有用户命令或仓库入口。
use super::*;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
const BEFORE: &str = "{\"card\":[10,20,120,60],\"lineY\":40}\n";
const AFTER: &str = "{\"card\":[10,20,120,60],\"lineY\":90}\n";
#[derive(Debug)]
pub struct Uncertain(&'static str);
impl std::fmt::Display for Uncertain {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}
impl std::error::Error for Uncertain {}

fn git(dir: &Path, args: &[&str]) -> Result<String> {
    let mut child = Command::new("/usr/bin/git")
        .process_group(0)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("HOME", "/var/empty")
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "user.name=Rota Preview",
            "-c",
            "user.email=preview@localhost",
            "-c",
            "protocol.allow=never",
        ])
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let group = child.id() as i32;
    let start = std::time::Instant::now();
    while child
        .try_wait()
        .map_err(|_| Uncertain("无法确认 Git 退出"))?
        .is_none()
    {
        if start.elapsed() > Duration::from_secs(10) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Uncertain("Git 超时，已保留现场").into());
        }
        thread::sleep(Duration::from_millis(8));
    }
    // 只探测本次创建的组，不向可能复用的 PID 发送终止信号。
    if unsafe { libc::kill(-group, 0) } == 0
        || std::io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH)
    {
        return Err(Uncertain("无法确认 Git 进程组退出").into());
    }
    let out = child.wait_with_output()?;
    if !out.status.success() {
        return Err(format!("Git {} 未成功，已保留现场", args[0]).into());
    }
    Ok(String::from_utf8(out.stdout)?.trim().to_owned())
}
fn clean(dir: &Path) -> Result<()> {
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
pub fn free(root: &Path) -> Result<i64> {
    let mut st = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    let path = std::ffi::CString::new(root.as_os_str().as_encoded_bytes())?;
    if unsafe { libc::statvfs(path.as_ptr(), st.as_mut_ptr()) } != 0 {
        return Err("无法确认可用磁盘空间".into());
    }
    let st = unsafe { st.assume_init() };
    Ok((st.f_bavail as i64).saturating_mul(st.f_frsize as i64))
}
fn overlap(s: &str) -> Result<bool> {
    let x: V = serde_json::from_str(s)?;
    let num = |v: &V| v.as_i64().ok_or("样例坐标错误");
    let top = num(&x["card"][1])?;
    let bottom = top + num(&x["card"][3])?;
    let y = num(&x["lineY"])?;
    Ok((top..=bottom).contains(&y))
}
pub fn inspect_fixture() -> Result<V> {
    if !overlap(BEFORE)? {
        return Err("样例未复现遮挡，不提出修复".into());
    }
    Ok(serde_json::from_str(BEFORE)?)
}
fn creation(owned: &Path) -> Result<String> {
    let mut keys = Vec::new();
    for name in [
        "",
        "owner",
        "sample",
        "sample/.git",
        "worker",
        "worker/.git",
    ] {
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
pub fn completed(root: &Path, j: &flow::Job, writer: &str) -> bool {
    let owned = root.join(&j.a);
    uuid::Uuid::parse_str(&j.a).is_ok()
        && !owned.is_symlink()
        && creation(&owned).is_ok_and(|c| c == j.creation)
        && !owned.join("completed").is_symlink()
        && !owned.join("proof").is_symlink()
        && fs::read_to_string(owned.join("completed")).is_ok_and(|s| s == writer)
        && fs::read_to_string(owned.join("proof")).is_ok_and(|s| s == j.head)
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
    let check = || j.check(&db);
    check()?;
    let owned = root.join(&j.a);
    let repo = owned.join("sample");
    let wt = owned.join("worker");
    let head = |p: &Path| git(p, &["rev-parse", "HEAD"]);
    if j.stage == "prepare" {
        check()?;
        fs::create_dir(&owned)?;
        check()?;
        fs::create_dir(&repo)?;
        check()?;
        write_new(owned.join("owner"), &j.a)?;
        check()?;
        git(&repo, &["init", "-b", "main"])?;
        check()?;
        fs::write(repo.join("layout.json"), BEFORE)?;
        check()?;
        git(&repo, &["add", "layout.json"])?;
        check()?;
        git(&repo, &["commit", "-m", "复现连线遮挡"])?;
        let base = head(&repo)?;
        check()?;
        git(
            &repo,
            &[
                "worktree",
                "add",
                "-b",
                "fix",
                wt.to_str().ok_or("目录无效")?,
            ],
        )?;
        check()?;
        fs::write(wt.join("layout.json"), AFTER)?;
        check()?;
        git(&wt, &["commit", "-am", "连线绕开卡片"])?;
        clean(&wt)?;
        return Ok(json!({"base":base,"head":head(&wt)?,"creation":creation(&owned)?}));
    }
    if owned.is_symlink()
        || !creation(&owned).is_ok_and(|c| c == j.creation)
        || owned.join("proof").is_symlink()
        || repo.is_symlink()
        || repo.join(".git").is_symlink()
        || !fs::read_to_string(owned.join("owner")).is_ok_and(|a| a == j.a)
    {
        return Err(Uncertain("目录归属不符").into());
    }
    let base = &j.base;
    let target = &j.head;
    clean(&repo)?;
    let actual = head(&repo)?;
    if git(&repo, &["branch", "--show-current"])? != "main" {
        return Err("样例主分支已改变".into());
    }
    if j.stage == "verify" {
        if actual != *target
            || fs::read_to_string(owned.join("proof"))? != *target
            || fs::read_to_string(repo.join("layout.json"))? != AFTER
        {
            return Err("主线或原始交付证据不符".into());
        }
        return Ok(json!({"head":actual}));
    }
    if j.stage == "cleanup" {
        if actual != *target || fs::read_to_string(owned.join("proof"))? != *target {
            return Err("交付证据不匹配".into());
        }
        if wt.try_exists()? {
            clean(&wt)?;
            if head(&wt)? != *target
                || git(&wt, &["branch", "--show-current"])? != "fix"
                || git(
                    &wt,
                    &["rev-parse", "--path-format=absolute", "--git-common-dir"],
                )? != repo.join(".git").to_string_lossy()
            {
                return Err("工作树归属改变".into());
            }
            check()?;
            if creation(&owned)? != j.creation {
                return Err(Uncertain("工作树已替换").into());
            }
            git(
                &repo,
                &["worktree", "remove", wt.to_str().ok_or("目录无效")?],
            )?;
        }
        return Ok(json!({"head":actual}));
    }
    clean(&wt)?;
    if head(&wt)? != *target
        || git(&repo, &["rev-parse", &format!("{target}^")])? != *base
        || git(&repo, &["diff", "--name-only", base, target])? != "layout.json"
    {
        return Err("候选或基线已变化".into());
    }
    let before = git(&repo, &["show", &format!("{base}:layout.json")])?;
    let after = git(&repo, &["show", &format!("{target}:layout.json")])?;
    if before != BEFORE.trim() || after != AFTER.trim() {
        return Err("差异超出演练范围".into());
    }
    if actual != *base && j.stage != "merge" {
        return Err("待合入基线已变化".into());
    }
    if j.stage == "review" {
        return Ok(json!({"files":1,"head":target}));
    }
    if !overlap(&before)? || overlap(&after)? {
        return Err("布局检查未通过".into());
    }
    if j.stage == "test" {
        return Ok(json!({"before":true,"after":false,
            "original":serde_json::from_str::<V>(&before)?,
            "fixed":serde_json::from_str::<V>(&after)?}));
    }
    if j.stage != "merge" {
        return Err("执行阶段无效".into());
    }
    if actual != *base && !recovery {
        return Err("合入前主线已变化，保留现场".into());
    }
    if actual == *base && !recovery {
        check()?;
        git(&repo, &["merge", "--ff-only", target])?;
    }
    if head(&repo)? != *target {
        return Err("未确认合入，已停止重放".into());
    }
    if overlap(&fs::read_to_string(repo.join("layout.json"))?)? {
        return Err("合入后复查未通过".into());
    }
    check()?;
    if !recovery {
        write_new(owned.join("completed"), &j.completion_key())?;
        check()?;
        write_new(owned.join("proof"), target)?;
    } else if fs::read_to_string(owned.join("proof"))? != *target {
        return Err("原合入凭证不符".into());
    }
    Ok(json!({"head":target,"recovered":recovery}))
}
#[test]
fn layout() -> Result<()> {
    assert!(overlap(BEFORE)?);
    assert!(!overlap(AFTER)?);
    assert!(overlap("{}").is_err());
    Ok(())
}
