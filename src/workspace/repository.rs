use super::*;
use std::collections::BTreeSet;

// 绑定只读取来源仓库。普通窗口在本人的真实仓库上准备和执行，自动复核与合入仍限隔离实例，由 exclusive 收紧。
const DATA: [&str; 3] = ["e0-Preview", "e0-Preview-Backups", "e0-Window"];

pub fn isolated(root: &Path) -> Result<bool> {
    Ok(root.canonicalize()?.parent() == Some(env::temp_dir().canonicalize()?.as_path()))
}

pub const DENIED: &str = "macOS 没有允许 e0 读取此目录。限制来自 macOS，请在系统设置的「隐私与安全性 · 文件与文件夹」中允许 e0 后重试";

fn unreadable(e: std::io::Error) -> Box<dyn std::error::Error> {
    match e.kind() {
        std::io::ErrorKind::NotFound => "目录不存在，请重新选择".into(),
        std::io::ErrorKind::PermissionDenied => DENIED.into(),
        _ => format!("无法读取目录：{e}").into(),
    }
}

// 不调用 Git，只核对路径、归属和管理目录。返回规范路径与仓库身份。
fn locate(root: &Path, path: &str) -> Result<(PathBuf, String)> {
    let root = root.canonicalize()?;
    let given = Path::new(path);
    if !given.is_absolute()
        || path.chars().any(char::is_control)
        || given
            .components()
            .any(|c| c == std::path::Component::ParentDir)
    {
        return Err("需要目录的规范绝对路径".into());
    }
    let repo = given.canonicalize().map_err(unreadable)?;
    for dir in given.ancestors() {
        if dir.symlink_metadata().map_err(unreadable)?.is_symlink() {
            return Err(format!(
                "路径经过符号链接，实际位置是 {}，请直接选择该目录",
                repo.display()
            )
            .into());
        }
    }
    let dir = repo.metadata()?;
    if !dir.is_dir() {
        return Err("所选项不是目录".into());
    }
    let support = env::var_os("HOME").map(|v| Path::new(&v).join("Library/Application Support"));
    let mut data = vec![root.clone(), backup::store(&root)];
    for parent in root.parent().into_iter().chain(support.as_deref()) {
        data.extend(
            DATA.iter()
                .filter_map(|v| parent.join(v).canonicalize().ok()),
        );
    }
    if data.iter().any(|v| repo.starts_with(v)) {
        return Err("所选目录属于 e0 数据目录，不能绑定".into());
    }
    if data.iter().any(|v| v.starts_with(&repo)) {
        return Err("所选目录包含 e0 数据目录，不能绑定".into());
    }
    if isolated(&root)? && !repo.starts_with(env::temp_dir().canonicalize()?) {
        return Err("隔离实例仅可绑定临时根内的独立仓库".into());
    }
    let admin = repo.join(".git");
    let meta = match fs::symlink_metadata(&admin) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if repo.join("HEAD").is_file() && repo.join("objects").is_dir() {
                return Err("这是裸仓库或 Git 管理目录，没有工作文件，不能绑定".into());
            }
            if let Some(top) = repo.ancestors().skip(1).find(|v| v.join(".git").exists()) {
                return Err(
                    format!("所选目录位于仓库 {} 内，请选择仓库根目录", top.display()).into(),
                );
            }
            return Err("所选目录不是 Git 仓库".into());
        }
        Err(e) => return Err(unreadable(e)),
    };
    if meta.is_symlink() {
        return Err("仓库的 .git 是符号链接，管理目录越界，不能绑定".into());
    }
    if !meta.is_dir() {
        return Err("这是关联工作树或子模块，请选择它的主仓库".into());
    }
    let user = unsafe { libc::geteuid() };
    if dir.uid() != user || meta.uid() != user {
        return Err("仓库目录不属于当前用户，不能绑定".into());
    }
    if meta.dev() != root.metadata()?.dev() {
        return Err("仓库与 e0 数据不在同一磁盘卷，不能绑定".into());
    }
    for entry in [
        "config",
        "config.worktree",
        "HEAD",
        "packed-refs",
        "index",
        "refs",
        "refs/heads",
        "objects",
        "objects/info",
        "objects/pack",
        "worktrees",
    ] {
        if admin.join(entry).is_symlink() {
            return Err(format!("仓库的 .git/{entry} 是符号链接，管理目录越界，不能绑定").into());
        }
    }
    for (entry, reason) in [
        ("commondir", "仓库管理目录指向其他仓库，不能绑定"),
        (
            "objects/info/alternates",
            "仓库借用其他位置的 Git 对象（alternates），不能绑定",
        ),
    ] {
        let file = admin.join(entry);
        if file.exists() || file.is_symlink() {
            return Err(reason.into());
        }
    }
    let key = hash(json!([dir.dev(), dir.ino(), meta.dev(), meta.ino()]).to_string());
    Ok((repo, key))
}

// 只列出名称，不展开 include，也不读取可能含凭据的取值。
fn config(repo: &Path) -> Result<Vec<String>> {
    let mut keys = vec![];
    for file in [".git/config", ".git/config.worktree"] {
        if !repo.join(file).is_file() {
            continue;
        }
        let raw = git(
            repo,
            &[
                "config",
                "--file",
                file,
                "--no-includes",
                "--name-only",
                "--list",
                "-z",
            ],
        )
        .map_err(|e| explain(e, "Git 无法读取仓库配置，请先修复 .git/config"))?;
        keys.extend(raw.split_terminator('\0').map(str::to_owned));
    }
    Ok(keys)
}

// 按名称找出会改变读取范围、或让 e0 无法停用外部程序的配置。
fn unsafe_config(keys: &[String]) -> Option<&'static str> {
    keys.iter().find_map(|name| {
        if name.starts_with("include.") || name.starts_with("includeif.") {
            Some("仓库配置用 include 或 includeIf 引入外部文件，e0 无法核对其中的程序")
        } else if name == "core.worktree" {
            Some("仓库配置 core.worktree 重定向了工作目录")
        } else if name == "extensions.partialclone" || name.ends_with(".promisor") {
            Some("这是部分克隆，缺少的对象需要联网获取")
        } else if name.starts_with("filter.") && name.contains(['=', '\n']) {
            Some("仓库含名称异常的过滤器，无法停用")
        } else {
            None
        }
    })
}
// 先按名称拒绝会改变读取范围的配置，再运行其他 Git 命令。
pub fn vet(repo: &Path) -> Result<()> {
    match unsafe_config(&config(repo)?) {
        Some(why) => Err(format!("{why}，不能绑定").into()),
        None => Ok(()),
    }
}

fn filters(keys: &[String]) -> BTreeSet<&str> {
    keys.iter()
        .filter_map(|k| k.strip_prefix("filter.")?.rsplit_once('.'))
        .map(|(name, _)| name)
        .collect()
}
// 内容过滤程序没有总开关，只能逐个停用。
fn unfiltered(names: &BTreeSet<&str>) -> Vec<String> {
    let mut args = vec![];
    for name in names {
        for value in ["clean=", "smudge=", "process=", "required=false"] {
            args.extend(["-c".to_owned(), format!("filter.{name}.{value}")]);
        }
    }
    args
}

// 真实仓库的检出和归集可能较慢。
pub(crate) const LONG: Duration = Duration::from_secs(300);
// 在来源仓库及其工作树中运行 Git。每次使用前重读实际生效的配置，执行期间新写入的过滤程序同样停用。
pub(crate) struct Quiet<'a> {
    dir: &'a Path,
    off: Vec<String>,
}
impl<'a> Quiet<'a> {
    pub(crate) fn new(dir: &'a Path) -> Result<Self> {
        let raw = git(
            dir,
            &["config", "--list", "--no-includes", "--name-only", "-z"],
        )
        .map_err(|e| explain(e, "Git 无法读取仓库配置，请先修复 .git/config"))?;
        let keys: Vec<String> = raw.split_terminator('\0').map(str::to_owned).collect();
        if let Some(why) = unsafe_config(&keys) {
            return Err(format!("{why}。请还原该配置后重试").into());
        }
        let off = unfiltered(&filters(&keys));
        Ok(Self { dir, off })
    }
    pub(crate) fn run(&self, args: &[&str]) -> Result<String> {
        let all: Vec<&str> = self
            .off
            .iter()
            .map(String::as_str)
            .chain(args.iter().copied())
            .collect();
        git_within(self.dir, &all, LONG)
    }
    // 首次执行前工作树须与提交一致，连被忽略的文件也不应存在。子仓库有自己的配置，不进入其中核对。
    pub(crate) fn clean(&self) -> Result<()> {
        if self.changed(&["--ignored"])? {
            return Err(
                "工作树与基线提交不一致。常见原因是换行规则，或仅大小写不同的文件名".into(),
            );
        }
        Ok(())
    }
    // 归集候选之后不应再有改动，依赖目录等被忽略的文件除外。
    pub(crate) fn settled(&self) -> Result<()> {
        if self.changed(&[])? {
            return Err("工作树有尚未归集的改动".into());
        }
        Ok(())
    }
    fn changed(&self, extra: &[&str]) -> Result<bool> {
        let mut args = vec![
            "status",
            "--porcelain",
            "--untracked-files=all",
            "--ignore-submodules=dirty",
        ];
        args.extend(extra);
        Ok(self.dir.is_symlink() || !self.run(&args)?.is_empty())
    }
}

pub fn inspect(root: &Path, path: &str) -> Result<V> {
    let (repo, key) = locate(root, path)?;
    let path = repo.to_str().ok_or("路径不是有效的 UTF-8 文本")?;
    vet(&repo)?;
    let read = |args: &[&str], reason: &str| git(&repo, args).map_err(|e| explain(e, reason));
    let broken = "Git 无法读取此仓库，请先修复";
    if read(&["rev-parse", "--is-bare-repository"], broken)? == "true" {
        return Err("这是裸仓库，没有工作文件，不能绑定".into());
    }
    let top = read(&["rev-parse", "--show-toplevel"], broken)?;
    if Path::new(&top).canonicalize()? != repo {
        return Err("仓库根与所选目录不符".into());
    }
    let head = read(
        &["symbolic-ref", "--quiet", "HEAD"],
        "仓库处于分离 HEAD，请先切换到目标分支",
    )?;
    let branch = head
        .strip_prefix("refs/heads/")
        .ok_or("HEAD 未指向本地分支，请先切换到目标分支")?;
    let base = read(
        &["rev-parse", "--verify", "HEAD^{commit}"],
        "当前分支还没有提交，请先提交一次",
    )?;
    Ok(json!({"path":path,"key":key,"branch":branch,"base":base}))
}

// 绑定时的提示。未提交改动和忽略文件只计数，统计超时也不阻止绑定。
pub fn survey(path: &str) -> Result<V> {
    let repo = Path::new(path);
    let admin = repo.join(".git");
    let keys = config(repo)?;
    let any = |prefixes: &[&str]| {
        keys.iter()
            .any(|k| prefixes.iter().any(|prefix| k.starts_with(prefix)))
    };
    let filters = filters(&keys);
    let mut args = unfiltered(&filters);
    args.extend(
        [
            "status",
            "--porcelain=v1",
            "-z",
            "--no-renames",
            "--untracked-files=normal",
            "--ignored=traditional",
            "--ignore-submodules=all",
        ]
        .map(str::to_owned),
    );
    let args = args.iter().map(String::as_str).collect::<Vec<_>>();
    let counts = git_within(repo, &args, Duration::from_secs(4))
        .ok()
        .map(|raw| {
            let rows = raw.split_terminator('\0').count();
            let ignored = raw
                .split_terminator('\0')
                .filter(|v| v.starts_with("!!"))
                .count();
            (rows - ignored, ignored)
        });

    let mut notes = vec![];
    let mut note = |item: &str, rule: &str, text: &str| {
        notes.push(json!({"item":item,"rule":rule,"text":text}));
    };
    let remotes = keys
        .iter()
        .filter_map(|k| k.strip_prefix("remote.")?.rsplit_once('.'))
        .map(|(name, _)| name)
        .collect::<BTreeSet<_>>();
    if !remotes.is_empty() {
        let names = remotes.into_iter().collect::<Vec<_>>().join("、");
        note("远端", "允许", &format!("{names}。不连接、不拉取、不推送"));
    }
    let hooks = fs::read_dir(admin.join("hooks")).is_ok_and(|dir| {
        dir.flatten()
            .any(|v| !v.file_name().to_string_lossy().ends_with(".sample"))
    });
    if hooks || any(&["core.hookspath"]) {
        note("钩子", "停用", "e0 的 Git 命令不运行仓库钩子");
    }
    let attributes = repo.join(".gitattributes");
    let tracked = attributes
        .symlink_metadata()
        .is_ok_and(|m| m.is_file() && m.len() < 1 << 20)
        && fs::read(&attributes)
            .is_ok_and(|raw| String::from_utf8_lossy(&raw).contains("filter=lfs"));
    if tracked || any(&["lfs.", "filter.lfs."]) || admin.join("lfs").exists() {
        note("LFS", "停用", "不下载、不转换大文件，工作树中只有指针文件");
    }
    if filters.iter().any(|v| *v != "lfs") {
        note("过滤器", "停用", "e0 的 Git 命令不运行内容过滤程序");
    }
    if any(&["submodule."]) || repo.join(".gitmodules").exists() {
        note("子模块", "允许", "不初始化、不更新，其中的改动不计入提示");
    }
    if any(&["credential.", "core.askpass"]) {
        note("凭据助手", "停用", "e0 的 Git 命令不读取登录凭据");
    }
    if any(&[
        "alias.",
        "core.editor",
        "core.fsmonitor",
        "core.pager",
        "core.sshcommand",
        "commit.gpgsign",
        "diff.",
        "gpg.",
        "merge.",
    ]) {
        note(
            "外部程序",
            "停用",
            "监视、签名、差异和合并等自定义程序不运行",
        );
    }
    let trees = fs::read_dir(admin.join("worktrees")).map_or(0, |dir| dir.flatten().count());
    if trees > 0 {
        note("已有工作树", "允许", &format!("{trees} 个，不修改、不清理"));
    }
    Ok(
        json!({"changes":counts.map(|v|v.0),"ignored":counts.map(|v|v.1),"notes":notes,"checked":now()}),
    )
}

// 核对来源仓库仍是绑定时的那一个。隔离实例要求独占、干净且停在基线。
// 普通窗口使用本人的真实仓库，本人可以继续提交和改动，只核对目录身份和基线提交。
pub(crate) fn source(root: &Path, b: &V) -> Result<()> {
    let path = field(b, "path", 1024)?;
    if isolated(root)? {
        if exclusive(root, path)? != *b {
            return Err("仓库身份或基线已变化".into());
        }
        return Ok(());
    }
    let (repo, key) = locate(root, path)?;
    if b["key"] != key {
        return Err("绑定的仓库目录已被替换".into());
    }
    let base = format!("{}^{{commit}}", field(b, "base", 64)?);
    if !answers(&repo, &["cat-file", "-e", &base])? {
        return Err("仓库中已找不到基线提交".into());
    }
    Ok(())
}
// 工作树从绑定时的基线建立。仓库已前进时请本人更新基线，不在旧代码上执行。
pub(crate) fn latest(root: &Path, b: &V) -> Result<()> {
    let live = inspect(root, field(b, "path", 1024)?)?;
    if live["key"] != b["key"] {
        return Err("绑定的仓库目录已被替换，请重新绑定或解除绑定".into());
    }
    if live["base"] != b["base"] {
        return Err("仓库已有新提交。请在「项目仓库」中重新选择同一目录，更新基线后再准备".into());
    }
    Ok(())
}

// 自动复核、合入和回收会改动来源仓库的主线，暂只开放给隔离实例中配置简单且干净的临时仓库。
pub fn exclusive(root: &Path, path: &str) -> Result<V> {
    if !isolated(root)? {
        return Err("普通窗口暂不支持自动复核与合入，候选保留在独占工作树".into());
    }
    let mut live = inspect(root, path)?;
    let repo = Path::new(path);
    // 禁止来源仓库通过本地配置加载外部过滤器、监视程序或重定向工作目录。
    if config(repo)?.iter().any(|k| {
        !matches!(
            k.as_str(),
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
    clean(repo)?;
    live.as_object_mut().ok_or("仓库信息无效")?.remove("branch");
    Ok(live)
}

pub fn binding(db: &Db, p: &str) -> Result<Option<V>> {
    Ok(db.query_row("select i.target,i.expected_state,p.repo_key from project p join request r on r.scope=p.project_id join intent i using(receipt_id)
    where p.project_id=? and i.action='bindRepository' and i.outcome='done' and i.intent_id='repo-'||p.project_id",[p],|r|Ok(json!({"path":r.get::<_,String>(0)?,"base":r.get::<_,String>(1)?,"key":r.get::<_,String>(2)?}))).optional()?)
}

// 路径和基线取自当前绑定，目标分支与提示取自同一次绑定的命令收据。
pub fn view(db: &Db, p: &str) -> Result<V> {
    let Some(b) = binding(db, p)? else {
        return Ok(V::Null);
    };
    let saved: Option<String> = db.query_row(
        "select json_extract(result_ref,'$.repository') from intent join request using(receipt_id)
         where intent_id='repo-'||?",
        [p],
        |r| r.get(0),
    )?;
    let mut view = match saved {
        Some(raw) => serde_json::from_str(&raw)?,
        None => json!({}),
    };
    let fields = view.as_object_mut().ok_or("绑定记录无效")?;
    fields.remove("key");
    for name in ["path", "base"] {
        fields.insert(name.into(), b[name].clone());
    }
    Ok(view)
}

// 项目讨论每次发送前读取。目录移动或被替换后停止使用，不沿用旧路径。
pub fn folder(db: &Db, root: &Path, p: &str) -> Result<V> {
    let Some(b) = binding(db, p)? else {
        return Ok(V::Null);
    };
    let (path, key) = locate(root, field(&b, "path", 1024)?)
        .map_err(|e| format!("绑定的仓库不可用：{e}。请重新绑定或解除绑定"))?;
    if b["key"] != key {
        return Err("绑定的仓库目录已被替换，请重新绑定或解除绑定".into());
    }
    Ok(json!({"path":path}))
}

// 保留的现场仍依赖原仓库，不能换绑。
pub fn idle(db: &Db, p: &str) -> Result<()> {
    if db.query_row(
        "select exists(select 1 from operation where project=? and stage not in ('done','failed'))",
        [p],
        |r| r.get::<_, bool>(0),
    )? {
        return Err("有执行尚未结束，请等待完成或取消后再更改仓库".into());
    }
    Ok(())
}

pub fn available(db: &Db, p: &str, key: &str) -> Result<()> {
    let owner: Option<String> = db
        .query_row(
            "select display_name from project where repo_key=? and project_id<>?",
            [key, p],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(name) = owner {
        return Err(format!("该仓库已绑定到项目「{name}」，请先在那里解除绑定").into());
    }
    Ok(())
}

// 旧绑定改用含收据的编号保留，当前绑定始终只有一条。
fn archive(db: &Db, p: &str) -> Result<bool> {
    Ok(db.execute(
        "update intent set intent_id=intent_id||'-'||receipt_id
         where intent_id='repo-'||? and action='bindRepository'",
        [p],
    )? == 1)
}

pub fn bind(db: &Db, p: &str, b: &V, receipt: &str) -> Result<()> {
    let path = field(b, "path", 1024)?;
    let key = field(b, "key", 64)?;
    let base = field(b, "base", 64)?;
    let old = binding(db, p)?;
    if old.is_some() {
        idle(db, p)?;
    }
    available(db, p, key)?;
    archive(db, p)?;
    db.execute("update project set repo_key=? where project_id=?", [key, p])?;
    db.execute(
        "insert into intent values(?1,?2,'bindRepository',?3,?4,'done')",
        params![format!("repo-{p}"), receipt, path, base],
    )?;
    let action = match old {
        None => "已绑定仓库",
        Some(old) if old["key"] == key && old["path"] == path => "已重新核对仓库",
        Some(_) => "已换绑仓库",
    };
    let branch = field(b, "branch", 1024)?;
    board::emit(
        db,
        p,
        "repository",
        p,
        &format!("{action} {path} · {branch} · {base:.10}"),
    )
}

pub fn unbind(db: &Db, p: &str) -> Result<()> {
    let old = binding(db, p)?.ok_or("项目未绑定仓库")?;
    idle(db, p)?;
    if !archive(db, p)? {
        return Err("绑定已变化，请刷新后重试".into());
    }
    db.execute(
        "update project set repo_key=project_id where project_id=?",
        [p],
    )?;
    let path = field(&old, "path", 1024)?;
    board::emit(
        db,
        p,
        "repository",
        p,
        &format!("已解除仓库绑定 {path}，仓库内容未改动"),
    )
}

pub(super) fn prepare(root: &Path, j: &flow::Job, check: impl Fn() -> Result<()>) -> Result<V> {
    let b = &j.repository;
    let path = field(b, "path", 1024)?;
    let repo = Path::new(path);
    let base = field(b, "base", 64)?;
    let owned = root.join(&j.a);
    let worker = owned.join("worker");
    let sample = isolated(root)?;
    let verify = || -> Result<()> {
        source(root, b)?;
        check()
    };
    let first = || -> Result<Quiet<'_>> {
        if !sample {
            latest(root, b)?;
        }
        verify()?;
        Quiet::new(repo)
    };
    let quiet = first().map_err(prerequisite_error)?;
    // 按提交里的对象大小核对空间。隔离实例只接受预留额度内的普通文件。
    // 真实仓库的链接照常检出，子模块留空目录，不联网获取。
    let entries = quiet.run(&[
        "ls-tree",
        "-r",
        "--format=%(objectmode) %(objectsize)",
        base,
    ])?;
    let mut size = 0_i64;
    for entry in entries.lines() {
        let mut fields = entry.split_whitespace();
        let mode = fields.next().unwrap_or_default();
        if sample && !matches!(mode, "100644" | "100755") {
            return Err(Prerequisite("仅可准备普通文件，禁止链接和子模块".into()).into());
        }
        let bytes = match fields.next().ok_or("缺少文件大小")? {
            "-" => 0,
            n => n.parse::<i64>()?,
        };
        size = size.saturating_add(bytes.max(4096));
    }
    if sample && size > flow::COST {
        return Err(Prerequisite("工作树超出预留额度".into()).into());
    }
    if free(root)?.saturating_sub(size) < flow::FLOOR {
        return Err(Prerequisite(SPACE.into()).into());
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
        Ok(())
    };
    verify()?;
    verify_owner()?;
    if worker.try_exists()? || worker.is_symlink() {
        return Err("工作树路径已占用".into());
    }
    check()?;
    quiet.run(&[
        "worktree",
        "add",
        "--detach",
        worker.to_str().ok_or("目录无效")?,
        base,
    ])?;
    // 检出已结束。即使期间收到停止信号，也要完成只读核对，把可验证的回执交回调度器。
    verify_owner()?;
    Quiet::new(&worker)?.clean()?;
    if git(&worker, &["rev-parse", "HEAD"])? != base
        || git(&worker, &["rev-parse", "--git-common-dir"])?
            != repo.join(".git").to_str().ok_or("仓库路径无效")?
    {
        return Err("工作树归属或基线不符".into());
    }
    source(root, b)?;
    verify_owner()?;
    Ok(
        json!({"base":base,"repo":b["key"],"creation":creation_for(&owned,&["","owner","worker","worker/.git"])?}),
    )
}

pub(super) fn identity(owned: &Path) -> Result<String> {
    creation_for(owned, &["", "owner", "worker", "worker/.git"])
}

pub(crate) fn prepared(root: &Path, j: &flow::Job, receipt: &V) -> bool {
    let owned = root.join(&j.a);
    uuid::Uuid::parse_str(&j.a).is_ok()
        && identity(&owned).is_ok_and(|v| receipt["creation"] == v)
        && fs::read_to_string(owned.join("owner")).is_ok_and(|v| v == j.a)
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
    recovery: bool,
    check: impl Fn() -> Result<()>,
) -> Result<V> {
    let b = &j.repository;
    let owned = root.join(&j.a);
    let worker = owned.join("worker");
    let path = field(b, "path", 1024)?;
    let repo = Path::new(path);
    let common = repo.join(".git");
    let verify = |expected: &str| -> Result<()> {
        let live = exclusive(root, path)?;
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
        settled(&worker)?;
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

// 把修改时间设到将来。索引早于文件时，Git 重写索引会重新读取内容，包括 write-tree 这类看似不读工作树的命令。
#[cfg(test)]
pub(crate) fn unsettle(file: &Path) -> Result<()> {
    let later = std::time::SystemTime::now() + Duration::from_secs(3600);
    fs::File::options()
        .write(true)
        .open(file)?
        .set_modified(later)?;
    Ok(())
}
// 归集发生在系统保护之外。仓库、工作树和其中嵌套仓库配置的过滤程序都不能借此运行，
// 包括执行期间才写入的。对照命令证明这些程序本来会运行。
#[test]
fn collecting_runs_no_repository_programs() -> Result<()> {
    struct Dir(PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let base = Dir(test_dir().join(format!("e0-test-{}", id())));
    let (repo, mark) = (base.0.join("repo"), base.0.join("ran"));
    let nested = repo.join("nested");
    fs::create_dir_all(&nested)?;
    let ran = || {
        let ran = mark.exists();
        let _ = fs::remove_file(&mark);
        ran
    };
    let clean = format!("/bin/sh -c '/usr/bin/touch {}; /bin/cat'", mark.display());
    for (dir, file, name) in [(&repo, "a.txt", "outer"), (&nested, "b.txt", "inner")] {
        git(dir, &["init", "--quiet", "-b", "main"])?;
        fs::write(dir.join(".gitattributes"), format!("*.txt filter={name}\n"))?;
        fs::write(dir.join(file), "一\n")?;
        git(dir, &["add", ".gitattributes", file])?;
        git(dir, &["commit", "--quiet", "-m", "基线"])?;
        // 基线之后才写入，相当于执行期间改了配置。
        git(dir, &["config", &format!("filter.{name}.clean"), &clean])?;
        fs::write(dir.join(file), "一\n二\n")?;
    }
    unsettle(&repo.join("a.txt"))?;
    git(&repo, &["add", "-A"])?;
    assert!(ran(), "对照命令没有运行过滤程序");
    git(&repo, &["write-tree"])?;
    assert!(ran(), "对照的 write-tree 没有运行过滤程序");
    fs::write(repo.join("a.txt"), "一\n二\n三\n")?;
    unsettle(&repo.join("a.txt"))?;
    fs::write(nested.join("b.txt"), "一\n二\n三\n")?;
    let quiet = Quiet::new(&repo)?;
    quiet.run(&["add", "-A"])?;
    assert!(!ran(), "归集运行了过滤程序");
    quiet.run(&["write-tree"])?;
    assert!(!ran(), "生成目录树运行了过滤程序");
    quiet.run(&["commit", "--quiet", "-m", "归集"])?;
    assert!(!ran(), "提交运行了过滤程序");
    quiet.settled()?;
    assert!(!ran(), "核对运行了过滤程序");
    // 引入外部文件的配置无法逐项停用，直接拒绝。
    git(&repo, &["config", "include.path", "../other"])?;
    let error = Quiet::new(&repo).err().ok_or("应当拒绝")?.to_string();
    assert!(error.contains("include"), "{error}");
    Ok(())
}

// Git 没有给出回答时，不能写成仓库的问题。逐个让读取命令落空，核对错误的类型和文字都不变。
#[test]
fn uncertain_reads_are_not_repository_faults() -> Result<()> {
    struct Dirs(PathBuf);
    impl Drop for Dirs {
        fn drop(&mut self) {
            GIT_UNSURE.set("");
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let base = Dirs(test_dir().join(format!("e0-test-{}", id())));
    let (root, repo) = (base.0.join("root"), base.0.join("repo"));
    fs::create_dir_all(&root)?;
    fs::create_dir(&repo)?;
    git(&repo, &["init", "--quiet", "-b", "main"])?;
    let path = repo.to_str().unwrap();
    // Git 明确回答失败时仍给出具体原因。
    let empty = inspect(&root, path).unwrap_err();
    assert!(empty.to_string().contains("还没有提交"), "{empty}");
    git(&repo, &["commit", "--quiet", "--allow-empty", "-m", "基线"])?;
    inspect(&root, path)?;
    for name in [
        "config",
        "--is-bare-repository",
        "--show-toplevel",
        "symbolic-ref",
        "HEAD^{commit}",
    ] {
        GIT_UNSURE.set(name);
        let error = inspect(&root, path).unwrap_err();
        assert!(error.is::<Uncertain>(), "{name} {error}");
        assert!(prerequisite_error(error).is::<Uncertain>());
        assert!(answers(&repo, &[name]).unwrap_err().is::<Uncertain>());
    }
    GIT_UNSURE.set("");
    assert!(answers(&repo, &["rev-parse", "--verify", "HEAD"])?);
    assert!(!answers(&repo, &["rev-parse", "--verify", "absent"])?);
    // 真实超时同样如此。
    let late = git_within(&repo, &["status"], Duration::ZERO).unwrap_err();
    assert!(explain(late, "仓库有问题").is::<Uncertain>());
    Ok(())
}
