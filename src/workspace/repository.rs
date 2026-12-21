use super::*;

// W1 只接受隔离实例和同一临时根中的独立仓库。不能把实例自身或关联工作树当作来源。
pub fn inspect(root: &Path, path: &str) -> Result<V> {
    let temp = env::temp_dir().canonicalize()?;
    let root = root.canonicalize()?;
    let repo = Path::new(path);
    if root.parent() != Some(&temp)
        || !repo.starts_with(&temp)
        || repo == temp
        || repo.starts_with(&root)
        || root.starts_with(repo)
        || path.chars().any(char::is_control)
        || repo.canonicalize()?.as_os_str() != repo.as_os_str()
    {
        return Err("仅可绑定临时根内独立仓库的规范绝对路径".into());
    }
    let admin = repo.join(".git");
    let meta = fs::symlink_metadata(&admin)?;
    if !meta.is_dir() || meta.dev() != root.metadata()?.dev() {
        return Err("需要同卷独立 Git 仓库".into());
    }
    for entry in [
        "config",
        "HEAD",
        "objects",
        "refs",
        "index",
        "worktrees",
        "commondir",
        "objects/info/alternates",
    ] {
        let file = admin.join(entry);
        if file.is_symlink()
            || (matches!(entry, "commondir" | "objects/info/alternates") && file.exists())
        {
            return Err("仓库管理目录越界".into());
        }
    }
    // 禁止来源仓库通过本地配置加载外部过滤器、监视程序或重定向工作目录。
    let config = git(
        repo,
        &[
            "config",
            "--file",
            ".git/config",
            "--no-includes",
            "--name-only",
            "--list",
        ],
    )?;
    if config.lines().any(|k| {
        !matches!(
            k,
            "core.repositoryformatversion"
                | "core.filemode"
                | "core.bare"
                | "core.logallrefupdates"
                | "core.ignorecase"
                | "core.precomposeunicode"
                | "user.name"
                | "user.email"
        )
    }) {
        return Err("隔离仓库含未许可的 Git 配置".into());
    }
    if git(repo, &["rev-parse", "--show-toplevel"])? != path {
        return Err("仓库根不符".into());
    }
    clean(repo)?;
    let base = git(repo, &["rev-parse", "--verify", "HEAD^{commit}"])?;
    let dir = repo.metadata()?;
    let key = hash(json!([dir.dev(), dir.ino(), meta.dev(), meta.ino()]).to_string());
    Ok(json!({"path":path,"key":key,"base":base}))
}

pub fn binding(db: &Db, p: &str) -> Result<Option<V>> {
    Ok(db.query_row("select i.target,i.expected_state,p.repo_key from project p join request r on r.scope=p.project_id join intent i using(receipt_id)
    where p.project_id=? and i.action='bindRepository' and i.outcome='done' and i.intent_id='repo-'||p.project_id",[p],|r|Ok(json!({"path":r.get::<_,String>(0)?,"base":r.get::<_,String>(1)?,"key":r.get::<_,String>(2)?}))).optional()?)
}

pub fn bind(db: &Db, p: &str, b: &V, receipt: &str) -> Result<()> {
    if db.execute(
        "update project set repo_key=? where project_id=? and repo_key=project_id",
        params![field(b, "key", 64)?, p],
    )? != 1
    {
        return Err("项目已绑定仓库".into());
    }
    db.execute(
        "insert into intent values(?1,?2,'bindRepository',?3,?4,'done')",
        params![
            format!("repo-{p}"),
            receipt,
            field(b, "path", 1024)?,
            field(b, "base", 64)?
        ],
    )?;
    board::emit(db, p, "repository", p, "已确认隔离仓库与基线")
}

pub(super) fn prepare(
    root: &Path,
    j: &flow::Job,
    b: &V,
    check: impl Fn() -> Result<()>,
) -> Result<V> {
    let path = field(b, "path", 1024)?;
    let repo = Path::new(path);
    let base = field(b, "base", 64)?;
    let owned = root.join(&j.a);
    let worker = owned.join("worker");
    let verify = || -> Result<()> {
        if inspect(root, path)? != *b {
            return Err("仓库身份或基线已变化".into());
        }
        check()
    };
    verify().map_err(|e| Prerequisite(e.to_string()))?;
    // 按提交里的对象大小核对预留，拒绝链接和需要另行授权的子模块。
    let entries = git(
        repo,
        &[
            "ls-tree",
            "-r",
            "--format=%(objectmode) %(objectsize)",
            base,
        ],
    )?;
    let mut available = flow::COST;
    for entry in entries.lines() {
        let mut fields = entry.split_whitespace();
        if !matches!(fields.next(), Some("100644" | "100755")) {
            return Err(Prerequisite("仅可准备普通文件，禁止链接和子模块".into()).into());
        }
        let size = fields.next().ok_or("缺少文件大小")?.parse::<i64>()?;
        available = available.saturating_sub(size.max(4096));
        if available < 0 {
            return Err(Prerequisite("工作树超出预留额度".into()).into());
        }
    }
    check()?;
    fs::create_dir(&owned)?;
    let identity = fs::symlink_metadata(&owned)?;
    check()?;
    write_new(owned.join("owner"), &j.a)?;
    let owner = owned.join("owner");
    let token = fs::symlink_metadata(&owner)?;
    let verify_owner = || -> Result<()> {
        for (file, original) in [(&owned, &identity), (&owner, &token)] {
            let current = fs::symlink_metadata(file)?;
            if current.is_symlink()
                || current.dev() != original.dev()
                || current.ino() != original.ino()
            {
                return Err("工作树归属变化".into());
            }
        }
        if fs::read_to_string(&owner)? != j.a {
            return Err("归属凭证不符".into());
        }
        check()
    };
    verify()?;
    verify_owner()?;
    if worker.try_exists()? || worker.is_symlink() {
        return Err("工作树路径已占用".into());
    }
    git(
        repo,
        &[
            "worktree",
            "add",
            "--detach",
            worker.to_str().ok_or("目录无效")?,
            base,
        ],
    )?;
    verify_owner()?;
    clean(&worker)?;
    if git(&worker, &["rev-parse", "HEAD"])? != base
        || git(&worker, &["rev-parse", "--git-common-dir"])?
            != repo.join(".git").to_str().ok_or("仓库路径无效")?
    {
        return Err("工作树归属或基线不符".into());
    }
    verify()?;
    verify_owner()?;
    Ok(
        json!({"base":base,"repo":b["key"],"creation":creation_for(&owned,&["","owner","worker","worker/.git"])?}),
    )
}

pub(super) fn identity(owned: &Path) -> Result<String> {
    creation_for(owned, &["", "owner", "worker", "worker/.git"])
}

// Git 状态会隐藏空目录、assume-unchanged 和 skip-worktree。回收前按提交逐项核对。
fn exact_files(worker: &Path, target: &str) -> Result<()> {
    let mut entries = std::collections::HashSet::new();
    let mut dirs = vec![worker.to_owned()];
    while let Some(dir) = dirs.pop() {
        for item in fs::read_dir(dir)? {
            let path = item?.path();
            let name = path
                .strip_prefix(worker)?
                .to_str()
                .ok_or("文件名无法核对")?;
            if name == ".git" {
                continue;
            }
            let m = path.symlink_metadata()?;
            if m.is_dir() {
                dirs.push(path.clone());
            } else if !m.is_file() || m.nlink() != 1 {
                return Err("文件归属异常".into());
            }
            entries.insert(name.to_owned());
        }
    }
    for row in git(worker, &["ls-tree", "-rtz", target])?.split_terminator('\0') {
        let (info, name) = row.split_once('\t').ok_or("目录清单无效")?;
        if !entries.remove(name)
            || (!info.starts_with("040000 tree ")
                && !info.ends_with(&git(worker, &["hash-object", "--no-filters", "--", name])?))
        {
            return Err("工作树有独有改动".into());
        }
    }
    if !entries.is_empty() {
        return Err("工作树有独有文件或目录".into());
    }
    Ok(())
}

pub(super) fn deliver(
    root: &Path,
    j: &flow::Job,
    b: &V,
    recovery: bool,
    check: impl Fn() -> Result<()>,
) -> Result<V> {
    let owned = root.join(&j.a);
    let worker = owned.join("worker");
    let path = field(b, "path", 1024)?;
    let repo = Path::new(path);
    let common = repo.join(".git");
    let verify = |expected: &str| -> Result<()> {
        let live = inspect(root, path)?;
        if live["key"] != b["key"]
            || live["base"] != expected
            || git(repo, &["symbolic-ref", "HEAD"])? != "refs/heads/main"
            || identity(&owned)? != j.creation
            || fs::read_to_string(owned.join("owner"))? != j.a
            || git(&worker, &["rev-parse", "--git-common-dir"])?
                != common.to_str().ok_or("仓库路径无效")?
            || git(&worker, &["rev-parse", "HEAD"])? != j.head
            || git(&worker, &["rev-parse", "HEAD^"])? != j.base
        {
            return Err("主线、候选或工作树归属已变化".into());
        }
        let admin = PathBuf::from(git(&worker, &["rev-parse", "--absolute-git-dir"])?);
        if admin.parent() != Some(common.join("worktrees").as_path())
            || admin.canonicalize()? != admin
            || fs::read_to_string(admin.join("HEAD"))?.trim() != j.head
            || Path::new(fs::read_to_string(admin.join("gitdir"))?.trim()) != worker.join(".git")
        {
            return Err("工作树登记不符".into());
        }
        check_operations(&common, &admin)?;
        clean(&worker)?;
        check()
    };
    if j.stage == "merge" && !recovery {
        verify(&j.base).map_err(|e| Prerequisite(e.to_string()))?;
        git(repo, &["merge", "--ff-only", "--no-edit", &j.head])?;
        verify(&j.head)?;
        write_new(owned.join("completed"), &j.completion_key())?;
        write_new(owned.join("proof"), &j.head)?;
    } else {
        verify(if j.stage == "cleanup" {
            field(b, "base", 64)?
        } else {
            &j.head
        })?;
        if fs::read_to_string(owned.join("proof"))? != j.head {
            return Err("合入凭证变化".into());
        }
    }
    if j.stage == "cleanup" {
        let before = free(root)?;
        git(repo, &["merge-base", "--is-ancestor", &j.head, "HEAD"])?;
        exact_files(&worker, &j.head)?;
        verify(field(b, "base", 64)?)?;
        let hold = owned.join("hold");
        if hold.try_exists()? || hold.is_symlink() {
            return Err("用户持有，归还后重新检查".into());
        }
        git(
            repo,
            &[
                "worktree",
                "remove",
                "--",
                worker.to_str().ok_or("路径无效")?,
            ],
        )?;
        return Ok(json!({"head":j.head,"delta":free(root).ok().map(|after|after-before)}));
    }
    Ok(json!({"head":j.head,"recovered":recovery}))
}
