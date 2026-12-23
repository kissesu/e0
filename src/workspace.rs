pub mod repository;
use super::*;
pub mod managed;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
pub(crate) const BEFORE: &str = "{\"card\":[10,20,120,60],\"lineY\":40}\n";
pub(crate) const AFTER: &str = "{\"card\":[10,20,120,60],\"lineY\":90}\n";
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
pub(super) fn overlap(s: &str) -> Result<bool> {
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
    creation_for(
        owned,
        &[
            "",
            "owner",
            "sample",
            "sample/.git",
            "worker",
            "worker/.git",
        ],
    )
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
    let repo = if let Some(binding) = &j.repository {
        let Ok(path) = field(binding, "path", 1024) else {
            return "无法核对";
        };
        if !repository::identity(&owned).is_ok_and(|c| c == j.creation)
            || !repository::exclusive(root, path).is_ok_and(|v| v["key"] == binding["key"])
        {
            return "无法核对";
        }
        Path::new(path).join(".git")
    } else {
        if !creation(&owned).is_ok_and(|c| c == j.creation) {
            return "无法核对";
        }
        owned.join("sample/.git")
    };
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
        && (if j.repository.is_some() {
            repository::identity(&owned)
        } else {
            creation(&owned)
        })
        .is_ok_and(|c| c == j.creation)
        && !owned.join("completed").is_symlink()
        && !owned.join("proof").is_symlink()
        && fs::read_to_string(owned.join("completed")).is_ok_and(|s| s == writer)
        && fs::read_to_string(owned.join("proof")).is_ok_and(|s| s == j.head)
}
#[derive(Debug)]
pub struct Prerequisite(String);
impl std::fmt::Display for Prerequisite {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "前置复验未通过 · {}。恢复现场后在原卡重试", self.0)
    }
}
impl std::error::Error for Prerequisite {}

// 只复查交付涉及的布局，主线移动时最多再采样一次。
fn stable_layout(mut sample: impl FnMut() -> Result<(String, bool, String)>) -> Result<()> {
    for _ in 0..2 {
        let (before, valid, after) = sample()?;
        if before == after {
            return if valid {
                Ok(())
            } else {
                Err("前置布局已失效".into())
            };
        }
    }
    Err("前置主线持续变化".into())
}
fn recheck(root: &Path, db: &Db, j: &flow::Job) -> Result<()> {
    let start = std::time::Instant::now();
    for (attempt, target) in flow::prerequisites(db, j)? {
        uuid::Uuid::parse_str(&attempt)?;
        let owned = root.join(&attempt);
        if db
            .prepare("select 1 from candidate where attempt_id=? and policy_id='ordinary'")?
            .exists([&attempt])?
        {
            let binding = repository::binding(db, &j.p)?.ok_or("前置仓库缺失")?;
            let repo = Path::new(field(&binding, "path", 1024)?);
            if repository::exclusive(root, field(&binding, "path", 1024)?)? != binding
                || fs::read_to_string(owned.join("proof"))? != target
                || git(repo, &["merge-base", "--is-ancestor", &target, "HEAD"]).is_err()
            {
                return Err("前置交付已偏离主线".into());
            }
            continue;
        }
        let repo = owned.join("sample");
        let layout = repo.join("layout.json");
        for path in [&owned, &repo, &repo.join(".git")] {
            if !fs::symlink_metadata(path)?.is_dir() {
                return Err("前置样例目录归属不明".into());
            }
        }
        for (path, value) in [
            (owned.join("owner"), attempt),
            (owned.join("proof"), target.clone()),
        ] {
            let meta = fs::symlink_metadata(&path)?;
            if !meta.is_file()
                || meta.len() != value.len() as u64
                || fs::read_to_string(path)? != value
            {
                return Err("前置交付凭证不符".into());
            }
        }
        stable_layout(|| {
            j.ensure_active()?;
            if start.elapsed() > Duration::from_secs(8) {
                return Err("前置复验超时".into());
            }
            let read_head = || {
                git(
                    &repo,
                    &["rev-parse", "--verify", "refs/heads/main^{commit}"],
                )
            };
            let head = read_head()?;
            let meta = fs::symlink_metadata(&layout)?;
            let valid = meta.is_file()
                && meta.len() == AFTER.len() as u64
                && fs::read_to_string(&layout)? == AFTER
                && git(&repo, &["branch", "--show-current"])? == "main"
                && (head == target
                    || (git(&repo, &["merge-base", "--is-ancestor", &target, &head]).is_ok()
                        && git(
                            &repo,
                            &["diff", "--quiet", &target, &head, "--", "layout.json"],
                        )
                        .is_ok()));
            let after = read_head()?;
            if start.elapsed() > Duration::from_secs(8) {
                return Err("前置复验超时".into());
            }
            Ok((head, valid, after))
        })?;
    }
    Ok(())
}

// 样例只含一个文件，逐项检查也能识别 Git 忽略的空目录和隐藏改动。
fn reclaimable(owned: &Path) -> Result<()> {
    let wt = owned.join("worker");
    let common = owned.join("sample/.git");
    let admin = common.join("worktrees/worker");
    for path in [owned.join("hold"), admin.join("locked")] {
        if path.try_exists()? || path.is_symlink() {
            return Err("用户持有，归还后请重新检查".into());
        }
    }
    check_operations(&common, &admin)?;
    check_layout_files(owned, &wt)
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
fn check_layout_files(owned: &Path, wt: &Path) -> Result<()> {
    for entry in fs::read_dir(wt)? {
        let entry = entry?;
        if !entry.file_type()?.is_file()
            || !matches!(entry.file_name().to_str(), Some(".git" | "layout.json"))
        {
            return Err("存在独有内容，保留工作区".into());
        }
    }
    if fs::read(wt.join("layout.json"))? != AFTER.as_bytes()
        || fs::read(owned.join("sample/layout.json"))? != AFTER.as_bytes()
    {
        return Err("交付内容变化，保留工作区".into());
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
    if matches!(j.stage.as_str(), "prepare" | "merge" | "verify") {
        recheck(root, &db, j).map_err(|e| Prerequisite(e.to_string()))?;
    }
    let floor = flow::FLOOR
        + if j.repository.is_some() {
            flow::COST
        } else {
            0
        };
    let check = || -> Result<()> {
        if !recovery && free(root)? < floor {
            return Err("卷空间不足，停止写入".into());
        }
        j.check(&db)
    };
    check()?;
    if let Some(b) = &j.repository {
        return if j.stage == "prepare" {
            repository::prepare(root, j, b, check)
        } else {
            repository::deliver(root, j, b, recovery, check)
        };
    }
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
        managed::apply(&owned, &j.a, &j.writer, check)?;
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
        return Err(Prerequisite("样例主分支已改变，请核对主线后重试".into()).into());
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
        let before = free(root)?;
        if wt.try_exists()? {
            reclaimable(&owned)?;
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
            reclaimable(&owned)?;
            check()?;
            git(
                &repo,
                &["worktree", "remove", wt.to_str().ok_or("目录无效")?],
            )?;
        }
        if wt.try_exists()? || wt.is_symlink() {
            return Err(Uncertain("回收后目录仍存在").into());
        }
        return Ok(json!({"head":actual,"delta":free(root).ok().map(|after|after-before)}));
    }
    clean(&wt)?;
    if head(&wt)? != *target
        || git(&repo, &["rev-parse", &format!("{target}^")])? != *base
        || git(&repo, &["diff", "--name-only", base, target])? != "layout.json"
    {
        return Err(Prerequisite("候选或基线已变化，请重开修订更新候选".into()).into());
    }
    let before = git(&repo, &["show", &format!("{base}:layout.json")])?;
    let after = git(&repo, &["show", &format!("{target}:layout.json")])?;
    if actual != *base && !recovery {
        return Err(Prerequisite("主线已变化，未启动快进，请重开修订更新候选".into()).into());
    }
    let in_scope = before == BEFORE.trim() && after == AFTER.trim();
    if j.stage == "review" {
        return Ok(
            json!({"files":1,"base":base,"head":target,"verdict":if in_scope {"pass"}else{"reject"}}),
        );
    }
    if !in_scope {
        return Err("差异超出演练范围".into());
    }
    let original = overlap(&before)?;
    let fixed = overlap(&after)?;
    if j.stage == "test" {
        return Ok(
            json!({"base":base,"head":target,"before":original,"after":fixed,
            "original":serde_json::from_str::<V>(&before)?,
            "fixed":serde_json::from_str::<V>(&after)?}),
        );
    }
    if !original || fixed {
        return Err("布局检查未通过".into());
    }
    if j.stage != "merge" {
        return Err("执行阶段无效".into());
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

#[test]
fn bounded_layout_recheck() -> Result<()> {
    let mut calls = 0;
    assert!(
        stable_layout(|| {
            calls += 1;
            Ok(("a".into(), true, "b".into()))
        })
        .is_err()
    );
    assert_eq!(calls, 2);
    assert!(stable_layout(|| Ok(("a".into(), false, "a".into()))).is_err());
    let mut first = true;
    stable_layout(|| {
        Ok((
            if std::mem::take(&mut first) { "a" } else { "b" }.into(),
            true,
            "b".into(),
        ))
    })
}

#[test]
fn g1_hold_and_conflict() -> Result<()> {
    struct Fixture(PathBuf);
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let dir = test_dir().join(format!("e0-g1-{}", id()));
    fs::create_dir(&dir)?;
    let _guard = Fixture(dir.clone());
    fs::create_dir(dir.join("worker"))?;
    fs::create_dir_all(dir.join("sample/.git/worktrees/worker"))?;
    for sub in ["worker", "sample"] {
        fs::write(dir.join(sub).join("layout.json"), AFTER)?;
    }
    for marker in [
        "hold",
        "sample/.git/worktrees/worker/locked",
        "sample/.git/MERGE_HEAD",
        "worker/private",
    ] {
        let file = dir.join(marker);
        fs::write(&file, "保留")?;
        assert!(reclaimable(&dir).is_err());
        assert_eq!(fs::read_to_string(&file)?, "保留");
        fs::remove_file(file)?;
        reclaimable(&dir)?;
    }
    fs::create_dir(dir.join("worker/nested"))?;
    assert!(reclaimable(&dir).is_err());
    Ok(())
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
