//! 只管理宿主建立的工作环境。复核绑定候选内容，不能沿用旧工作树的结论。
use crate::db::*;
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Component, Path, PathBuf},
    process::{Command, Output},
};

// 同一修订一经领取就保持原环境。重开后上一修订的尝试不妨碍并行隔离。
pub fn isolate_parallel(db: &Connection, task: &str) -> Result<()> {
    db.execute("UPDATE tasks SET worktree=id WHERE id=? AND worktree='' AND state='queued' AND origin!='timer'
         AND NOT EXISTS(SELECT 1 FROM attempts a WHERE a.task_id=tasks.id AND a.rev=tasks.rev)
         AND EXISTS(SELECT 1 FROM tasks t WHERE t.id<>tasks.id AND t.group_id=tasks.group_id AND t.worktree=''
             AND t.cleaned=0 AND (t.state='running' OR (t.state IN ('done','stopped','failed','unknown') AND t.build<>'')))",[task])?;
    Ok(())
}

pub fn work(root: &Path, group: &str) -> PathBuf {
    root.join("work").join(group)
}
pub fn scratch(root: &Path, task: &str, member: &str) -> PathBuf {
    root.join("drafts").join(task).join(member)
}
pub fn candidate(root: &Path, t: &Value) -> PathBuf {
    if field(t, "worktree").starts_with("W-") {
        root.join("trees").join(field(t, "worktree")).join("work")
    } else if field(t, "worktree").is_empty() {
        work(root, field(t, "group_id"))
    } else {
        root.join("trees").join(field(t, "id"))
    }
}

pub(crate) fn managed(root: &Path, dir: &Path) -> Result<()> {
    let mut path = root.to_path_buf();
    let relative = dir.strip_prefix(root)?;
    for part in relative.components() {
        ensure!(matches!(part, Component::Normal(_)), "工作路径越界");
        path.push(part);
        ensure!(!path.is_symlink(), "工作路径不能经过链接");
    }
    Ok(())
}

fn check(root: &Path, t: &Value) -> Result<()> {
    for key in ["id", "group_id"] {
        let name = required(t, key)?;
        ensure!(
            name.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'),
            "工作环境标识无效"
        );
    }
    managed(root, &work(root, field(t, "group_id")))?;
    managed(root, &candidate(root, t))?;
    managed(root, &root.join("drafts").join(field(t, "id")))
}

pub(crate) fn regular(path: &Path) -> Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    ensure!(file.metadata()?.is_file(), "只接受普通文件");
    Ok(file)
}

// 私有笔记由宿主在已确认回合间传递，模型始终只写获准的草稿区。
fn notebook(root: &Path, t: &Value, member: &str) -> Result<PathBuf> {
    check(root, t)?;
    let mut path = root
        .join("notes")
        .join(required(t, "group_id")?)
        .join(member);
    let goal = crate::goals::session_goal(t);
    if t["group_id"] == "core" {
        path.push(if goal.is_empty() {
            "general".to_string()
        } else {
            sha(goal)
        });
    }
    path.push(format!("{}.md", required(t, "provider")?));
    managed(root, &path)?;
    Ok(path)
}
pub fn restore_notes(root: &Path, t: &Value, member: &str, draft: &Path) -> Result<()> {
    let source = notebook(root, t, member)?;
    if !source.try_exists()? {
        return Ok(());
    }
    managed(root, draft)?;
    let mut copy = tempfile::NamedTempFile::new_in(draft)?;
    std::io::copy(&mut regular(&source)?, &mut copy)?;
    copy.persist(draft.join("NOTES.md"))?;
    Ok(())
}

pub fn retain_notes(root: &Path, t: &Value, member: &str, draft: &Path) -> Result<()> {
    use std::os::unix::fs::MetadataExt;
    let path = draft.join("NOTES.md");
    managed(root, &path)?;
    if !path.try_exists()? {
        return Ok(());
    }
    let mut source = regular(&path)?;
    ensure!(source.metadata()?.nlink() == 1, "不保留链接文件");
    let target = notebook(root, t, member)?;
    let parent = target.parent().context("缺少笔记目录")?;
    fs::create_dir_all(parent)?;
    let mut text = String::new();
    source.read_to_string(&mut text)?;
    let mut out = tempfile::NamedTempFile::new_in(parent)?;
    out.write_all(redact(&text).as_bytes())?;
    out.persist(target)?;
    Ok(())
}

pub fn digest(path: &Path) -> Result<String> {
    let mut file = regular(path)?;
    let mut buf = [0u8; 65536];
    let mut sum = Sha256::new();
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        sum.update(&buf[..n]);
    }
    Ok(format!("{:x}", sum.finalize()))
}

pub fn artifact(db: &Connection, root: &Path, job: &str, path: &str, name: &str) -> Result<String> {
    artifact_replacing(db, root, job, path, name, "")
}

pub fn artifact_replacing(
    db: &Connection,
    root: &Path,
    job: &str,
    path: &str,
    name: &str,
    previous: &str,
) -> Result<String> {
    let t = one(
        db,
        "SELECT t.id,t.group_id,t.goal_id,t.worktree,j.member_id FROM jobs j JOIN tasks t ON t.id=j.task_id WHERE j.id=?",
        [job],
    )?;
    check(root, &t)?;
    let task = field(&t, "id");
    let prior: String = if previous.is_empty() {
        db.query_row("SELECT coalesce((SELECT id FROM artifacts WHERE task_id=? AND name=? ORDER BY created_at DESC,rowid DESC LIMIT 1),'')",params![task,name],|r|r.get(0))?
    } else {
        db.query_row(
            "SELECT id FROM artifacts WHERE task_id=? AND id=?",
            params![task, previous],
            |r| r.get(0),
        )
        .context("被替代的成果不属于本任务")?
    };
    let dir = candidate(root, &t).canonicalize()?;
    let file = dir.join(path);
    managed(&dir, &file)?;
    let relative = file.strip_prefix(&dir)?;
    ensure!(
        !relative
            .components()
            .any(|c| c.as_os_str().eq_ignore_ascii_case(".git")),
        "不能把版本库管理文件作为成果"
    );
    let mut source = regular(&file)?;
    ensure!(source.metadata()?.nlink() == 1, "不能将硬链接作为成果");
    let target = root.join("artifacts");
    managed(root, &target)?;
    fs::create_dir_all(&target)?;
    let mut temp = tempfile::NamedTempFile::new_in(&target)?;
    std::io::copy(&mut source, &mut temp)?;
    temp.flush()?;
    temp.as_file().sync_all()?;
    let hash = digest(temp.path())?;
    ensure!(digest(&file)? == hash, "成果写入期间内容已变化，请重试");
    let key = id("A");
    let dest = target.join(&key);
    fs::create_dir(&dest)?;
    let saved = dest.join(file.file_name().context("缺少成果名称")?);
    temp.persist_noclobber(&saved)?;
    let member = field(&t, "member_id");
    db.execute("INSERT INTO artifacts(id,goal_id,task_id,member_id,name,path,hash,created_at,status,supersedes)
        VALUES(?,?,?,?,?,?,?,?,'形成候选',?)",params![key,field(&t,"goal_id"),task,member,name,saved.to_string_lossy(),hash,now(),prior])?;
    event(
        db,
        "artifact.created",
        task,
        member,
        json!({"artifact_id":key,"name":name,"sha256":hash,"supersedes":prior,"path":relative,"job_id":job}),
    )?;
    Ok(key)
}

// 签名包绑定实际运行的 Git。开发目录和系统测试直接使用本机 Git。
fn git_tool() -> Result<&'static Path> {
    let Some(expected) = option_env!("E0_GIT_SHA256") else {
        // 复跑不能写系统 xcrun 的共享缓存，直接用构建清单已核对的同版 Git。
        #[cfg(e0_replay_tests)]
        return Ok(Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../desktop/node_modules/dugite/git/bin/git"
        )));
        #[cfg(not(e0_replay_tests))]
        return Ok(Path::new("/usr/bin/git"));
    };
    static PROGRAM: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    if let Some(path) = PROGRAM.get() {
        return Ok(path);
    }
    let path = std::env::current_exe()?
        .parent()
        .context("缺少运行目录")?
        .join("runtime/git/bin/git");
    ensure!(
        path.canonicalize()? == path && digest(&path)? == expected,
        "同包 Git 与构建时的程序不符"
    );
    Ok(PROGRAM.get_or_init(|| path))
}

// 避免继承凭据、外部工具、全局过滤器和其他仓库的索引。
pub(crate) fn git_command(repo: &Path, args: &[&str]) -> Result<Output> {
    let program = git_tool()?;
    let mut cmd = Command::new(program);
    cmd.current_dir(repo).env_clear();
    if option_env!("E0_GIT_SHA256").is_some() {
        let dir = program.parent().context("缺少同包 Git 目录")?;
        cmd.env("GIT_EXEC_PATH", dir)
            .env("GIT_TEMPLATE_DIR", "")
            .env(
                "PATH",
                std::env::join_paths([dir, Path::new("/usr/bin"), Path::new("/bin")])?,
            );
    } else {
        cmd.env("PATH", "/usr/bin:/bin");
    }
    Ok(cmd
        .env("HOME", "/var/empty")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env(
            "GIT_ALLOW_PROTOCOL",
            if args.first() == Some(&"clone") {
                "file"
            } else {
                ""
            },
        )
        .env("GIT_CEILING_DIRECTORIES", repo.parent().unwrap_or(repo))
        .args([
            "-c",
            "user.name=e0",
            "-c",
            "user.email=local@e0.invalid",
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "commit.gpgSign=false",
            "-c",
            "submodule.recurse=false",
            "-c",
            "gc.auto=0",
            "-c",
            "maintenance.auto=false",
        ])
        .args(args)
        .output()?)
}
pub(crate) fn git_bytes(repo: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let output = git_command(repo, args)?;
    ensure!(
        output.status.success(),
        "工作树操作失败。{}",
        redact(std::str::from_utf8(&output.stderr).unwrap_or("Git 返回非文本错误"))
    );
    Ok(output.stdout)
}
pub(crate) fn git(repo: &Path, args: &[&str]) -> Result<String> {
    Ok(String::from_utf8(git_bytes(repo, args)?)?
        .trim()
        .to_string())
}
pub(crate) fn diff_check(repo: &Path, base: &str, commit: &str) -> Result<bool> {
    let result = git_command(
        repo,
        &[
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--check",
            base,
            commit,
            "--",
        ],
    )?;
    ensure!(
        result.stderr.is_empty(),
        "无法检查候选差异。{}",
        redact(&String::from_utf8_lossy(&result.stderr))
    );
    Ok(result.status.success())
}

pub(crate) fn check_repo(repo: &Path) -> Result<()> {
    let admin = repo.join(".git");
    ensure!(
        admin.symlink_metadata()?.is_dir(),
        "工作环境仅使用宿主管理的独立仓库"
    );
    let conf = admin.join("config");
    ensure!(
        conf.symlink_metadata()?.is_file() && !admin.join("config.worktree").exists(),
        "工作环境的仓库配置已变化"
    );
    let names = git(
        repo,
        &[
            "config",
            "--no-includes",
            "--local",
            "--name-only",
            "--list",
        ],
    )?;
    for name in names.lines() {
        ensure!(
            !name.starts_with("include")
                && !name.starts_with("filter.")
                && !name.starts_with("merge.")
                && !matches!(
                    name,
                    "core.worktree" | "core.sshcommand" | "core.attributesfile"
                ),
            "工作环境含有外部执行或重定向配置"
        );
    }
    ensure!(
        git(repo, &["rev-parse", "--show-toplevel"])? == repo.canonicalize()?.to_string_lossy(),
        "仓库根目录不匹配"
    );
    Ok(())
}

pub fn init(repo: &Path) -> Result<()> {
    ensure!(!repo.is_symlink(), "工作环境不能为链接");
    fs::create_dir_all(repo)?;
    let lock = File::open(repo)?;
    lock.lock()?;
    if !repo.join(".git").try_exists()? {
        ensure!(!repo.join(".git").is_symlink(), "工作环境的仓库目录无效");
        git(repo, &["init", "-q", "-b", "main"])?;
    }
    check_repo(repo)?;
    if !git_command(repo, &["rev-parse", "--verify", "HEAD"])?
        .status
        .success()
    {
        git(
            repo,
            &["commit", "-q", "--allow-empty", "-m", "建立群工作环境"],
        )?;
    }
    Ok(())
}

pub(crate) fn check_tree(repo: &Path, folder: &Path, branch: &str) -> Result<()> {
    let link = folder.join(".git");
    let mut marker = String::new();
    regular(&link)?.take(8192).read_to_string(&mut marker)?;
    let location = Path::new(
        marker
            .trim_end()
            .strip_prefix("gitdir: ")
            .context("工作树缺少管理目录")?,
    )
    .canonicalize()?;
    let admin = repo.join(".git/worktrees").canonicalize()?;
    ensure!(
        admin.starts_with(repo.canonicalize()?) && location.parent() == Some(&admin),
        "工作树不属于本群"
    );
    ensure!(
        Path::new(fs::read_to_string(location.join("gitdir"))?.trim_end()).canonicalize()?
            == link.canonicalize()?,
        "工作树登记路径不符"
    );
    ensure!(
        git(folder, &["symbolic-ref", "--short", "HEAD"])? == branch,
        "工作树已切换到非托管分支"
    );
    ensure!(
        git(folder, &["rev-parse", "--show-toplevel"])? == folder.canonicalize()?.to_string_lossy(),
        "工作树根目录不匹配"
    );
    Ok(())
}

fn existing_ref(repo: &Path, name: &str) -> Result<Option<String>> {
    let r = git_command(repo, &["rev-parse", "--verify", "--quiet", name])?;
    match r.status.code() {
        Some(0) => Ok(Some(String::from_utf8(r.stdout)?.trim().to_owned())),
        Some(1) => Ok(None),
        _ => anyhow::bail!("无法检查工作树引用"),
    }
}

fn text(path: &Path) -> Result<&str> {
    path.to_str().context("工作目录名称无效")
}

fn pending(root: &Path, key: &str, rev: i64) -> PathBuf {
    root.join("trees").join(format!(".{key}-{rev}.patch"))
}

pub(crate) fn commit(repo: &Path, message: &str) -> Result<String> {
    git(repo, &["add", "-A"])?;
    if !git_command(repo, &["diff", "--cached", "--quiet", "--no-ext-diff"])?
        .status
        .success()
    {
        git(repo, &["commit", "-q", "-m", message])?;
    }
    git(repo, &["rev-parse", "HEAD"])
}

pub fn prepare(root: &Path, t: &Value, member: &str) -> Result<(PathBuf, PathBuf)> {
    check(root, t)?;
    let key = required(t, "id")?;
    let repo = work(root, field(t, "group_id"));
    if !repo.join(".git").exists() {
        init(&repo)?
    }
    let folder = candidate(root, t);
    let draft = scratch(root, key, member);
    ensure!(
        !member.is_empty()
            && member
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'),
        "成员标识无效"
    );
    managed(root, &draft)?;
    if field(t, "worktree").starts_with("W-") {
        ensure!(folder.is_dir(), "清单工作树已收回");
    } else if folder != repo {
        let lock = File::open(&repo)?;
        lock.lock()?;
        check_repo(&repo)?;
        let branch = format!("trial/{key}");
        let basis = format!("refs/e0/bases/{key}");
        if !folder.exists() {
            fs::create_dir_all(root.join("trees"))?;
            let base = match existing_ref(&repo, &basis)? {
                Some(saved) => saved,
                None => {
                    let head = git(&repo, &["rev-parse", "HEAD"])?;
                    git(&repo, &["update-ref", &basis, &head])?;
                    head
                }
            };
            if existing_ref(&repo, &format!("refs/heads/{branch}"))?.is_some() {
                git(&repo, &["worktree", "add", "-q", text(&folder)?, &branch])?;
            } else {
                git(
                    &repo,
                    &[
                        "worktree",
                        "add",
                        "-q",
                        "-b",
                        &branch,
                        text(&folder)?,
                        &base,
                    ],
                )?;
            }
        }
        check_tree(&repo, &folder, &branch)?;
        let patch = pending(root, key, t["rev"].as_i64().unwrap_or(0));
        if patch.exists() {
            managed(root, &patch)?;
            if git(&folder, &["status", "--porcelain"])?.is_empty() {
                let applied = git_command(
                    &folder,
                    &["apply", "--3way", "--whitespace=nowarn", text(&patch)?],
                )?;
                if !applied.status.success()
                    && (git(&folder, &["ls-files", "-u"])?.is_empty()
                        || fs::read(&patch)?
                            .windows(b"GIT binary patch".len())
                            .any(|p| p == b"GIT binary patch"))
                {
                    // 二进制冲突等无法自动定位时交给产出者，在重新复核前必须处理掉这份差异。
                    let mut out = File::create_new(folder.join(format!("待整合-{key}.patch")))?;
                    std::io::copy(&mut regular(&patch)?, &mut out)?;
                    out.sync_all()?;
                }
            }
            fs::remove_file(&patch)?;
        }
    }
    fs::create_dir_all(&draft)?;
    Ok((folder, draft))
}

// 只查看最近一次复核。要求请求、复核者、实际成功回执、任务修订与当前工作树全部相符。
fn approval(db: &Connection, root: &Path, t: &Value, hash: &str) -> Result<Option<String>> {
    let key = field(t, "id");
    let Some((seq,verifier,attempt,raw))=db.query_row(
        "SELECT seq,member_id,attempt_id,data FROM events WHERE task_id=? AND kind IN ('verification.submitted','verification.requested') ORDER BY seq DESC LIMIT 1",
        [key],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?))).optional()? else{return Ok(None)};
    let report = parsed(&raw);
    if report["verdict"] != "supported"
        || report["stale"] != false
        || report["rev"] != t["rev"]
        || report["tree_hash"] != hash
        || report["current_hash"] != hash
        || attempt.is_empty()
    {
        return Ok(None);
    }
    let request = field(&report, "request");
    let Some((start,author))=db.query_row(
        "SELECT e.seq,e.member_id FROM events e JOIN members m ON m.id=?2 AND m.group_id=e.group_id AND m.role='ve'
        WHERE e.task_id=?1 AND e.kind='verification.requested' AND json_extract(e.data,'$.request')=?3
        AND json_extract(e.data,'$.verifier')=m.id AND json_extract(e.data,'$.basis.tree_hash')=?4
        AND json_extract(e.data,'$.basis.rev')=?5 AND e.seq<?6 ORDER BY e.seq DESC LIMIT 1",
        params![key,verifier,request,hash,t["rev"].as_i64(),seq],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?))).optional()? else{return Ok(None)};
    if let Some(artifact) = report["candidate"]["id"].as_str() {
        let Some((path, expected)) = db
            .query_row(
                "SELECT path,hash FROM artifacts a WHERE id=? AND task_id=? AND status='已验证'
            AND NOT EXISTS(SELECT 1 FROM artifacts b WHERE b.supersedes=a.id)",
                params![artifact, key],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()?
        else {
            return Ok(None);
        };
        let saved = Path::new(&path);
        if report["candidate"]["hash"] != expected
            || !saved.starts_with(root.join("artifacts"))
            || managed(root, saved).is_err()
            || digest(saved).as_deref().ok() != Some(expected.as_str())
        {
            return Ok(None);
        }
    }
    let mut receipts = db.prepare(
        "SELECT data FROM events WHERE id=?1 AND task_id=?2 AND member_id=?3 AND attempt_id=?4
        AND kind='receipt' AND seq>?5 AND seq<?6",
    )?;
    for item in report["receipts"].as_array().into_iter().flatten() {
        let id = item.as_str().unwrap_or_else(|| field(item, "id"));
        if let Some(data) = receipts
            .query_row(params![id, key, verifier, attempt, start, seq], |r| {
                r.get::<_, String>(0)
            })
            .optional()?
            && crate::ensemble::receipt_success(&parsed(&data))
        {
            return Ok(Some(author));
        }
    }
    Ok(None)
}

fn current(db: &Connection, t: &Value) -> Result<Option<Value>> {
    let rows=query(db,
        "SELECT t.*,coalesce(p.state,'active') goal_state,coalesce(p.goal_rev,t.goal_rev) current_goal
         FROM tasks t LEFT JOIN goals p ON p.id=t.goal_id
         WHERE t.id=? AND t.rev=? AND t.state=? AND t.group_id=? AND t.worktree=? AND t.cleaned=0
         AND t.state IN ('done','stopped','failed','unknown') AND NOT EXISTS(
             SELECT 1 FROM jobs j WHERE j.task_id=t.id AND j.state IN ('running','claimed'))",
        params![field(t,"id"),t["rev"].as_i64(),field(t,"state"),field(t,"group_id"),field(t,"worktree")])?;
    Ok(rows.into_iter().next())
}

fn pending_write(path: &Path, patch: &[u8]) -> Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(path.parent().context("缺少整合区")?)?;
    file.write_all(patch)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

fn retire_tree(
    store: &Store,
    t: &Value,
    repo: &Path,
    folder: &Path,
    record: &mut Value,
) -> Result<bool> {
    let root = &store.root;
    let key = field(t, "id");
    let rev = t["rev"].as_i64().context("任务缺少修订")?;
    let branch = format!("trial/{key}");
    let basis = format!("refs/e0/bases/{key}");
    let next = pending(root, key, rev + 1);
    if folder.exists() {
        check_tree(repo, folder, &branch)?;
        let base = existing_ref(repo, &basis)?.context("缺少工作树基线")?;
        let hash = tree_hash(folder)?;
        let author = store.read(|db| approval(db, root, t, &hash))?;
        let mut eligible = t["state"] == "done"
            && t["goal_rev"] == t["current_goal"]
            && t["goal_state"] != "terminated"
            && author.is_some()
            && !folder.join(format!("待整合-{key}.patch")).exists();
        if eligible && store.read(|db|Ok(db.query_row(
            "SELECT EXISTS(SELECT 1 FROM tasks WHERE group_id=? AND id<>? AND worktree='' AND state='running')",
            params![field(t,"group_id"),key],|r|r.get::<_,bool>(0))?))?{
            // 共享区仍有另一项工作正在写入，待下一个调度点核对基线。
            return Ok(false)
        }
        git(folder, &["add", "-A"])?;
        if eligible {
            let result=git_command(folder,&["diff","--cached","--check",&base])?;
            // 即使验证者支持，也不能把带冲突标志的文件合入。
            if result.stdout.windows(b"leftover conflict marker".len()).any(|p|p==b"leftover conflict marker"){
                eligible=false;
            }
        }
        let patch = git_bytes(
            folder,
            &[
                "diff",
                "--cached",
                "--binary",
                "--full-index",
                "--no-ext-diff",
                "--no-textconv",
                &base,
                "--",
            ],
        )?;
        let mut merged = false;
        if !patch.is_empty() && eligible && t["goal_state"] == "active" {
            let applied = commit(folder, &format!("复核通过的并行工作 {key}"))?;
            // 共同环境里的人类修改同样是新基线，先留存再让产出者重新整合。
            // 若不留存，下一棵工作树仍从旧 HEAD 开始，会反复遇到同一处差异。
            let head = if !git(repo,&["status","--porcelain"])?.is_empty(){
                let saved=commit(repo,"保留整合前共同环境中的修改")?;
                store.write(|db|event(db,"worktree.checkpoint",key,"host",json!({"rev":rev,"commit":saved})))?;
                saved
            }else{git(repo,&["rev-parse","HEAD"])?};
            ensure!(tree_hash(folder)? == hash, "提交过程中候选已改变");
            let approved = store.read(|db| {
                Ok(current(db, t)?.is_some_and(|row| {
                    row["goal_state"] == "active" && row["goal_rev"] == row["current_goal"]
                }) && approval(db, root, t, &hash)?.is_some())
            })?;
            if !approved {
                return Ok(false);
            }
            // 上次已合入但在释放前中断时，只收尾，不再次合入。
            if head == applied
                || git_command(repo, &["merge-base", "--is-ancestor", &applied, &head])?
                    .status
                    .success()
            {
                merged = true
            } else if head == base && git(repo, &["status", "--porcelain"])?.is_empty() {
                git(repo, &["merge", "-q", "--ff-only", "--no-edit", &applied])?;
                ensure!(
                    git(repo, &["rev-parse", "HEAD"])? == applied,
                    "工作树合并结果未确认"
                );
                merged = true
            }
            if merged {
                record["commit"] = json!(applied);
                store.write(|db|{
                    if !db.query_row("SELECT EXISTS(SELECT 1 FROM events WHERE task_id=? AND kind='worktree.merged' AND json_extract(data,'$.commit')=?)",params![key,applied],|r|r.get::<_,bool>(0))?{
                        event(db,"worktree.merged",key,"host",json!({"rev":rev,"tree_hash":hash,"base":base,"commit":applied}))?;
                    }
                    Ok(())
                })?;
            }
        }
        if !patch.is_empty() && !merged {
            let reason = if t["goal_state"] == "terminated" || t["goal_rev"] != t["current_goal"]
            {
                "目标已终止或目标已变更"
            } else if t["state"] != "done" {
                "尝试未完成，保留实际差异"
            } else if !eligible {
                "当前候选缺少有效复核依据"
            } else if t["goal_state"] == "paused" {
                "目标暂停，恢复后整合"
            } else {
                "共同基线已变化，整合后重新复核"
            };
            if eligible {
                pending_write(&next, &patch)?
            }
            let raw = std::str::from_utf8(&patch).unwrap_or("差异含非文本内容");
            store.write(|db|{
                ensure!(current(db,t)?.is_some(),"任务修订已变更");
                if db.query_row("SELECT EXISTS(SELECT 1 FROM events WHERE task_id=? AND kind='worktree.diff' AND json_extract(data,'$.rev')=? AND json_extract(data,'$.sha256')=?)",params![key,rev,sha(&patch)],|r|r.get::<_,bool>(0))?{return Ok(())}
                event(db,"worktree.diff",key,"host",json!({"diff":raw,"sha256":sha(&patch),"bytes":patch.len(),
                  "reason":reason,"rev":rev,"tree_hash":hash,"base":base,"integration":eligible,"producer":author}))?;
                Ok(())
            })?;
        }
        ensure!(
            tree_hash(folder)? == hash && store.read(|db| Ok(current(db, t)?.is_some()))?,
            "释放前工作树已变化"
        );
        git(repo, &["worktree", "remove", "--force", text(folder)?])?;
        record["tree"] = json!(folder);
        record["merged"] = json!(merged);
        record["base"] = json!(base);
    } else if let Some(marker)=store.read(|db|Ok(db.query_row(
        "SELECT data FROM events WHERE task_id=? AND kind='worktree.merged' AND json_extract(data,'$.rev')=? ORDER BY seq DESC LIMIT 1",
        params![key,rev],|r|r.get::<_,String>(0)).optional()?))?{
        let data=parsed(&marker);
        record["merged"]=json!(true);
        record["tree"]=json!(folder);
        record["base"]=data["base"].clone();
        record["commit"]=data["commit"].clone();
    }
    if existing_ref(repo, &format!("refs/heads/{branch}"))?.is_some() {
        git(repo, &["branch", "-D", &branch])?;
    }
    git(repo, &["update-ref", "-d", &basis])?;
    ensure!(
        !folder.exists() && existing_ref(repo, &format!("refs/heads/{branch}"))?.is_none(),
        "未能完整释放工作树"
    );
    if next.exists()
        && t["state"] == "done"
        && t["goal_state"] != "terminated"
        && t["goal_rev"] == t["current_goal"]
    {
        let hash = digest(&next)?;
        let producer=store.read(|db|Ok(db.query_row(
            "SELECT m.id FROM events e JOIN members m ON m.group_id=?1 AND m.status='active' AND m.role IN ('en','co','re')
            WHERE e.task_id=?2 AND e.kind='worktree.diff' AND json_extract(e.data,'$.rev')=?3
            AND json_extract(e.data,'$.sha256')=?4 AND json_extract(e.data,'$.integration')=1
            ORDER BY e.seq DESC,(m.id=json_extract(e.data,'$.producer')) DESC,(m.role='co') DESC LIMIT 1",
            params![field(t,"group_id"),key,rev,hash],|r|r.get::<_,String>(0)).optional()?))?;
        let producer = producer
            .filter(|p| !p.is_empty())
            .context("缺少可接续整合的产出成员或差异依据")?;
        record["producer"] = json!(producer);
        record["integration"] = json!(true);
        record["patch_hash"] = json!(hash);
    }
    Ok(true)
}

pub fn cleanup(store: &Store, t: &Value) -> Result<()> {
    let root = &store.root;
    check(root, t)?;
    let Some(row) = store.read(|db| current(db, t))? else {
        return Ok(());
    };
    let t = &row;
    let key = field(t, "id");
    let rev = t["rev"].as_i64().context("缺少任务修订")?;
    let folder = candidate(root, t);
    let repo = work(root, field(t, "group_id"));
    let draft = root.join("drafts").join(key);
    let _lock = if repo.exists() {
        let lock = File::open(&repo)?;
        lock.lock()?;
        Some(lock)
    } else {
        None
    };
    if store.read(|db| current(db, t))?.is_none() {
        return Ok(());
    }
    if draft.exists() {
        fs::remove_dir_all(&draft)?
    }
    let mut record = json!({"draft":draft,"removed":!draft.exists(),"rev":rev});
    // 清单工作树由整件事共同持有，子任务只能收回自己的草稿。
    if field(t, "worktree").starts_with("W-") {
        record["worktree"] = t["worktree"].clone();
    } else if repo.join(".git").exists() {
        check_repo(&repo)?;
        if folder != repo {
            if !retire_tree(store, t, &repo, &folder, &mut record)? {
                return Ok(());
            }
        } else if t["state"] == "done" {
            record["commit"] = json!(commit(&repo, &format!("保留任务 {key} 的工作进度"))?);
        }
    } else {
        ensure!(
            !folder.exists() || folder == repo,
            "工作树缺少托管仓库，保留现场"
        );
    }
    for n in [rev.saturating_sub(1), rev] {
        let old = pending(root, key, n);
        if old.exists() {
            managed(root, &old)?;
            fs::remove_file(old)?;
        }
    }
    store.write(|db|{
        let latest=current(db,t)?.context("清理时任务已换版")?;
        event(db,"resources.cleaned",key,"host",record.clone())?;
        if record["integration"]==true && latest["goal_state"]!="terminated" && latest["goal_rev"]==latest["current_goal"]{
            let producer=field(&record,"producer");
            db.execute("UPDATE tasks SET rev=rev+1,state='queued',member_id=?,cleaned=0,updated_at=?,progress='待整合与复核' WHERE id=?",params![producer,now(),key])?;
            event(db,"worktree.integration",key,producer,json!({"rev":rev+1,"prior":rev,"patch_hash":record["patch_hash"]}))?;
            enqueue(db,key,producer,"integration","基线已变更。原差异已带到新工作树，请检查实际变化及冲突，处理可能留下的待整合补丁，再对组合后的内容提交独立复核。")?;
        }else{
            db.execute("UPDATE tasks SET cleaned=1 WHERE id=? AND rev=?",params![key,rev])?;
        }
        Ok(())
    })
}

pub(crate) fn tree_hash(dir: &Path) -> Result<String> {
    hash_entries(dir, |_, _| {})
}

fn hash_entries(dir: &Path, mut seen: impl FnMut(&Path, &fs::Metadata)) -> Result<String> {
    let mut sum = Sha256::new();
    visit(dir, dir, &mut sum, &mut seen)?;
    Ok(format!("{:x}", sum.finalize()))
}

fn visit(
    folder: &Path,
    base: &Path,
    sum: &mut Sha256,
    seen: &mut impl FnMut(&Path, &fs::Metadata),
) -> Result<()> {
    let mut entries = fs::read_dir(folder)?.collect::<std::io::Result<Vec<_>>>()?;
    entries.sort_by_key(|item| item.file_name());
    for entry in entries {
        if entry.file_name() == ".git" {
            continue;
        }
        let p = entry.path();
        let meta = p.symlink_metadata()?;
        seen(&p, &meta);
        let name = p.strip_prefix(base)?.as_os_str().as_encoded_bytes();
        sum.update(name.len().to_be_bytes());
        sum.update(name);
        if meta.is_dir() {
            sum.update(b"D");
            visit(&p, base, sum, seen)?;
        } else if meta.is_symlink() {
            sum.update(b"L");
            sum.update(sha(fs::read_link(&p)?.as_os_str().as_encoded_bytes()));
        } else if meta.is_file() {
            sum.update(b"F");
            sum.update((meta.permissions().mode() & 0o111).to_be_bytes());
            sum.update(digest(&p)?);
        } else {
            anyhow::bail!("候选包含无法复核的文件类型")
        }
    }
    Ok(())
}

pub(crate) fn tree_record(db: &Connection, task: &str) -> Result<Value> {
    one(
        db,
        "SELECT id,rev,group_id,worktree,cleaned FROM tasks WHERE id=?",
        [task],
    )
}

pub fn tree_digest(db: &Connection, root: &Path, task: &str) -> Result<String> {
    let t = tree_record(db, task)?;
    check(root, &t)?;
    tree_hash(&candidate(root, &t))
}

// 仅保留本次读取的身份和变更时间，目录也参与核对，以发现新增、移除和重命名。
pub(crate) struct ReviewTree {
    pub record: Value,
    pub hash: Result<String>,
    entries: Vec<(PathBuf, fs::Metadata)>,
}

impl ReviewTree {
    pub fn read(root: &Path, record: Value) -> Self {
        let mut entries = Vec::new();
        let hash = check(root, &record).and_then(|_| {
            let dir = candidate(root, &record);
            entries.push((dir.clone(), dir.symlink_metadata()?));
            hash_entries(&dir, |p, meta| entries.push((p.to_owned(), meta.clone())))
        });
        Self {
            record,
            hash,
            entries,
        }
    }

    fn unchanged(&self) -> Result<bool> {
        for (path, old) in &self.entries {
            let current = match path.symlink_metadata() {
                Ok(meta) => meta,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
                Err(e) => return Err(e.into()),
            };
            if current.dev() != old.dev()
                || current.ino() != old.ino()
                || current.ctime() != old.ctime()
                || current.ctime_nsec() != old.ctime_nsec()
                || current.mtime() != old.mtime()
                || current.mtime_nsec() != old.mtime_nsec()
                || current.len() != old.len()
                || current.mode() != old.mode()
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    // 时间变化只触发重读，是否过期仍比较原来的内容摘要。持续变动时交由成员重试。
    pub fn refresh(&mut self, root: &Path) -> Result<()> {
        if self.hash.is_ok() && !self.unchanged()? {
            *self = Self::read(root, self.record.clone());
            ensure!(
                self.hash.is_err() || self.unchanged()?,
                "复核依据已变更，请重试"
            );
        }
        Ok(())
    }
}
