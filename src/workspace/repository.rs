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
