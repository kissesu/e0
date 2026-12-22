// 动作判定。供应商只提交请求，路径、命令、许可和控制状态均由 e0d 重新核对。
use super::*;
use std::path::Component;

mod redact;
mod search;
mod shell;

const SOURCE: &str = include_str!("rules.json");
pub const REPAIR: &str =
    "保护规则缺失或损坏，已停止派发。请在任务或项目动态中选择「恢复内置规则」后重试";
const PERMIT: i64 = 600_000;

pub fn integrity() -> String {
    hash(SOURCE)
}

// 派发依赖的全部内置规则。任何一条缺失、停用或改动都停止派发，恢复时一并重写。
fn built() -> [(&'static str, &'static str, String); 3] {
    [
        ("preview", "仅演练仓库", hash(flow::RULES)),
        ("ordinary", "临时文本", hash(flow::execution::RULE)),
        ("action", "任务工作树", integrity()),
    ]
}

// 首次建库和升级时登记一次。此后缺失或改动都视为损坏，只能由本人恢复。
// 早期实例没有普通任务策略，升级时补上。已有的行保持原样，内容过期时由本人恢复。
pub fn install(db: &Db) -> Result<()> {
    for (name, scope, digest) in built().into_iter().skip(1) {
        db.execute(
            "insert into policy select ?1,1,'built-in',?2,?3,1
             where not exists(select 1 from policy where policy_id=?1)",
            params![name, scope, digest],
        )?;
    }
    Ok(())
}

pub fn intact(db: &Db) -> Result<bool> {
    for (name, scope, digest) in built() {
        if !db.query_row(
            "select exists(select 1 from policy where policy_id=?1 and revision=1 and enabled=1
            and source='built-in' and protected_scope=?2 and integrity=?3)
            and not exists(select 1 from policy where policy_id=?1 and revision<>1)",
            params![name, scope, digest],
            |r| r.get::<_, bool>(0),
        )? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn rules(db: &Db) -> Result<V> {
    if !super::intact(db)? {
        return Err(REPAIR.into());
    }
    Ok(serde_json::from_str(SOURCE)?)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Outcome {
    Allow,
    Ask,
    Deny,
}
impl Outcome {
    pub fn name(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::Ask => "ask",
            Self::Deny => "deny",
        }
    }
}

// 一次请求可能带来多项影响，例如修改多个文件，按最严的一项处理。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    Read(String),
    // 搜索会读出范围内所有文件的内容，需另查其中的凭据文件。
    Search { path: String, globs: Vec<String> },
    Write(String),
    Command(String),
    Network(String),
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    pub call: String,
    pub cwd: Option<String>,
    pub effects: Vec<Effect>,
    digest: String,
}
impl Ask {
    // 摘要覆盖供应商给出的完整参数，任何改动都需要新的许可。
    pub fn new(call: &str, cwd: Option<&str>, effects: Vec<Effect>, params: &V) -> Self {
        Self {
            call: call.into(),
            cwd: cwd.map(str::to_owned),
            digest: hash(json!([cwd, params]).to_string()),
            effects,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verdict {
    pub outcome: Outcome,
    pub kind: &'static str,
    pub target: String,
    pub rule: String,
    pub reason: String,
}

fn verdict(rules: &V, rule: &str, kind: &'static str, target: String) -> Result<Verdict> {
    let entry = &rules["rules"][rule];
    let outcome = match entry[0].as_str() {
        Some("allow") => Outcome::Allow,
        Some("ask") => Outcome::Ask,
        Some("deny") => Outcome::Deny,
        _ => return Err(REPAIR.into()),
    };
    Ok(Verdict {
        outcome,
        kind,
        target,
        rule: rule.into(),
        reason: entry[1].as_str().ok_or(REPAIR)?.into(),
    })
}

fn like(pattern: &str, name: &str) -> bool {
    match pattern.split_once('*') {
        Some((head, tail)) => {
            name.len() >= head.len() + tail.len() && name.starts_with(head) && name.ends_with(tail)
        }
        None => pattern == name,
    }
}
fn listed(list: &V, name: &str) -> bool {
    list.as_array().is_some_and(|v| {
        v.iter()
            .any(|p| p.as_str().is_some_and(|pattern| like(pattern, name)))
    })
}
// 以命令词开头的规则。首词之后允许其他参数。
fn begins(list: &V, words: &[String]) -> bool {
    list.as_array().is_some_and(|v| {
        v.iter().filter_map(V::as_array).any(|rule| {
            !rule.is_empty()
                && rule.len() <= words.len()
                && rule.iter().zip(words).all(|(a, b)| a == b.as_str())
        })
    })
}

// 系统登记的主目录。不指定名字时取当前用户，不受 HOME 影响。
fn account(name: Option<&str>) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    let name = match name {
        Some(name) => Some(std::ffi::CString::new(name).ok()?),
        None => None,
    };
    let mut entry = std::mem::MaybeUninit::<libc::passwd>::zeroed();
    let mut buffer: Vec<libc::c_char> = vec![0; 16384];
    let mut found = std::ptr::null_mut();
    let (entry, data, size) = (entry.as_mut_ptr(), buffer.as_mut_ptr(), buffer.len());
    // 返回的字符串指向 buffer，离开本函数前已复制。
    unsafe {
        let code = match &name {
            Some(name) => libc::getpwnam_r(name.as_ptr(), entry, data, size, &mut found),
            None => libc::getpwuid_r(libc::getuid(), entry, data, size, &mut found),
        };
        if code != 0 || found.is_null() || (*found).pw_dir.is_null() {
            return None;
        }
        let dir = std::ffi::CStr::from_ptr((*found).pw_dir);
        Some(std::ffi::OsStr::from_bytes(dir.to_bytes()).into())
    }
}

// 默认卷按完整大小写折叠比较文件名，「ſ」等同「s」，「ﬁ」等同「fi」。
// 转大写会展开这类字符，前后各转一次小写得到统一写法。HFS+ 还会忽略不可见的格式字符，一并去掉。
fn fold(text: &str) -> String {
    text.chars()
        .filter(|c| {
            !matches!(*c, '\u{200c}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{206a}'..='\u{206f}' | '\u{feff}')
        })
        .collect::<String>()
        .to_lowercase()
        .to_uppercase()
        .to_lowercase()
}
fn folded(path: &Path) -> PathBuf {
    fold(&path.to_string_lossy()).into()
}
// 命令词对应的程序名。系统按文件名查找程序，等价写法会运行同一个程序。
fn base_name(word: &str) -> String {
    fold(word.rsplit('/').next().unwrap_or(word))
}
// 目录中登记的真实名称。尚不存在的部分保留请求中的写法。
fn settle(path: &Path) -> PathBuf {
    for known in path.ancestors() {
        if let Ok(real) = known.canonicalize() {
            return match path.strip_prefix(known) {
                Ok(rest) if !rest.as_os_str().is_empty() => real.join(rest),
                _ => real,
            };
        }
    }
    path.to_owned()
}

struct Tree {
    given: PathBuf,
    real: PathBuf,
    home: Option<PathBuf>,
    homes: Vec<PathBuf>,
    private: std::cell::OnceCell<Vec<(u64, u64)>>,
}
struct Located {
    plain: PathBuf,
    real: PathBuf,
    disk: PathBuf,
}
impl Tree {
    fn open(path: &Path) -> Result<Self> {
        if path.is_symlink() || !path.is_dir() {
            return Err("任务工作树缺失或已替换".into());
        }
        let home = env::var_os("HOME").map(PathBuf::from);
        Ok(Self {
            given: path.to_owned(),
            real: path.canonicalize()?,
            homes: home.clone().into_iter().chain(account(None)).collect(),
            home,
            private: std::cell::OnceCell::new(),
        })
    }
    // 登记目录的实际身份。同一路径换成其他目录后，旧许可不再匹配。
    fn identity(&self) -> Result<String> {
        let m = self.real.metadata()?;
        Ok(hash(
            json!([self.real.to_string_lossy(), m.dev(), m.ino()]).to_string(),
        ))
    }
    fn expand(&self, base: &Path, raw: &str) -> Result<PathBuf> {
        if raw.is_empty() || raw.contains('\0') || raw.len() > 4096 {
            return Err("路径无效".into());
        }
        // 「~名字」是该用户的主目录，「~+」是当前目录。其余写法无法确定位置，不当作普通文件名。
        if let Some(rest) = raw.strip_prefix('~') {
            let (name, rest) = rest.split_once('/').unwrap_or((rest, ""));
            let start = match name {
                "" => self.home.clone(),
                "+" => Some(base.to_owned()),
                name => account(Some(name)),
            };
            return Ok(start
                .ok_or("无法确定主目录")?
                .join(rest.trim_start_matches('/')));
        }
        for prefix in ["$HOME", "${HOME}"] {
            if let Some(rest) = raw.strip_prefix(prefix)
                && (rest.is_empty() || rest.starts_with('/'))
                && let Some(home) = &self.home
            {
                return Ok(home.join(rest.trim_start_matches('/')));
            }
        }
        Ok(base.join(raw))
    }
    // 逐段跟随链接，与系统打开文件的顺序一致，因此「链接/..」按链接目标的上级处理。
    // 不存在的部分保留字面值，新文件也能得到确定位置。
    fn locate(&self, base: &Path, raw: &str) -> Result<Located> {
        let path = self.expand(base, raw)?;
        let mut plain = PathBuf::from("/");
        for part in path.components() {
            match part {
                Component::ParentDir => {
                    plain.pop();
                }
                Component::Normal(name) => plain.push(name),
                _ => {}
            }
        }
        let split = |path: &Path| {
            let mut parts = path
                .components()
                .map(|c| c.as_os_str().to_owned())
                .collect::<Vec<_>>();
            parts.reverse();
            parts
        };
        let mut rest = split(&path);
        let mut real = PathBuf::from("/");
        let mut links = 0;
        while let Some(part) = rest.pop() {
            match part.to_str() {
                Some("/") => real = PathBuf::from("/"),
                Some(".") => {}
                Some("..") => {
                    real.pop();
                }
                _ => {
                    let next = real.join(&part);
                    if next.is_symlink() {
                        links += 1;
                        if links > 40 {
                            return Err("链接层数过多".into());
                        }
                        rest.extend(split(&fs::read_link(&next)?));
                    } else {
                        real = next;
                    }
                }
            }
        }
        Ok(Located {
            disk: settle(&real),
            plain,
            real,
        })
    }
    fn inside(&self, path: &Path) -> bool {
        path.starts_with(&self.real) || path.starts_with(&self.given)
    }
    // 同时核对字面路径、实际路径和目录中的真实名称，任一项属于凭据即拒绝。
    // 同一目录可能有其他写法，例如系统数据卷下的完整路径，因此再按目录身份核对。
    fn credential(&self, rules: &V, at: &Located) -> bool {
        self.named(rules, &at.plain)
            || self.named(rules, &at.real)
            || self.named(rules, &at.disk)
            || at
                .real
                .ancestors()
                .chain(at.disk.ancestors())
                .any(|path| self.stored(rules, path))
    }
    fn stored(&self, rules: &V, path: &Path) -> bool {
        let known = self.private.get_or_init(|| {
            let mut known = vec![];
            for home in &self.homes {
                for name in rules["credentials"]["home"]
                    .as_array()
                    .into_iter()
                    .flatten()
                {
                    if let Some(m) = name.as_str().and_then(|p| home.join(p).metadata().ok()) {
                        known.push((m.dev(), m.ino()));
                    }
                }
            }
            known
        });
        !known.is_empty()
            && path
                .metadata()
                .is_ok_and(|m| known.contains(&(m.dev(), m.ino())))
    }
    fn named(&self, rules: &V, path: &Path) -> bool {
        let rules = &rules["credentials"];
        let small = folded(path);
        let private = self
            .homes
            .iter()
            .flat_map(|h| [Some(h.clone()), h.canonicalize().ok()])
            .flatten()
            .any(|home| {
                small.strip_prefix(folded(&home)).is_ok_and(|rest| {
                    rules["home"].as_array().is_some_and(|v| {
                        v.iter().filter_map(V::as_str).any(|p| rest.starts_with(p))
                    })
                })
            });
        let rest = [&self.real, &self.given]
            .into_iter()
            .find_map(|tree| path.strip_prefix(tree).ok())
            .unwrap_or(path);
        private
            || rest.components().any(|c| {
                let name = fold(&c.as_os_str().to_string_lossy());
                listed(&rules["names"], &name) && !listed(&rules["except"], &name)
            })
    }
    fn show(&self, path: &Path) -> String {
        let text = if let Ok(rest) = path
            .strip_prefix(&self.real)
            .or_else(|_| path.strip_prefix(&self.given))
        {
            if rest.as_os_str().is_empty() {
                ".".into()
            } else {
                rest.to_string_lossy().into_owned()
            }
        } else if let Some(rest) = self.home.as_ref().and_then(|h| path.strip_prefix(h).ok()) {
            format!("~/{}", rest.to_string_lossy())
        } else {
            path.to_string_lossy().into_owned()
        };
        text.chars().filter(|c| !c.is_control()).take(400).collect()
    }
}

fn file(rules: &V, tree: &Tree, base: &Path, raw: &str, write: bool) -> Result<Verdict> {
    let kind = if write { "write" } else { "read" };
    let Ok(at) = tree.locate(base, raw) else {
        return verdict(rules, "unknown", kind, "无法解析的路径".into());
    };
    if tree.credential(rules, &at) {
        return verdict(rules, "credential", "credential", tree.show(&at.plain));
    }
    if !at.real.starts_with(&tree.real) {
        let rule = if tree.inside(&at.plain) {
            "link-escape"
        } else if write {
            "outside-write"
        } else {
            "outside-read"
        };
        return verdict(rules, rule, kind, tree.show(&at.plain));
    }
    let Ok(rest) = at.disk.strip_prefix(&tree.real) else {
        return verdict(rules, "link-escape", kind, tree.show(&at.plain));
    };
    let target = tree.show(&at.disk);
    let meta = at.real.symlink_metadata().ok();
    if let Some(m) = meta
        && if write {
            !m.is_file() || m.nlink() != 1
        } else {
            !m.is_file() && !m.is_dir()
        }
    {
        return verdict(rules, "irregular", kind, target);
    }
    if !write {
        return verdict(rules, "tree-read", kind, target);
    }
    let names = at
        .real
        .strip_prefix(&tree.real)?
        .components()
        .chain(rest.components())
        .map(|c| fold(&c.as_os_str().to_string_lossy()))
        .collect::<Vec<_>>();
    if names.iter().any(|n| n == ".git") {
        return verdict(rules, "git-data", "protect", target);
    }
    if names.iter().any(|n| listed(&rules["protected"], n)) {
        return verdict(rules, "protected", "protect", target);
    }
    verdict(rules, "tree-write", kind, target)
}

fn host(raw: &str) -> Option<String> {
    let rest = raw.split_once("://").map_or(raw, |(_, rest)| rest);
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let name = rest[..end].rsplit('@').next()?;
    let name = name.split(':').next()?.to_ascii_lowercase();
    (name.contains('.')
        && name.len() < 254
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-'))
    .then_some(name)
}

// 去掉环境赋值、包装程序和 Git 全局选项，还原真正执行的程序与子命令。
fn program(rules: &V, argv: &[String]) -> Vec<String> {
    let mut rest = argv;
    let mut wrapped = false;
    while let Some(word) = rest.first() {
        let assigned = word.split_once('=').is_some_and(|(name, _)| {
            !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        });
        let wrapper = listed(&rules["wrappers"], &base_name(word));
        if !assigned
            && !wrapper
            && !(wrapped
                && (word.starts_with('-') || word.bytes().all(|b| b.is_ascii_digit() || b == b's')))
        {
            break;
        }
        wrapped |= wrapper;
        rest = &rest[1..];
    }
    let Some((first, args)) = rest.split_first() else {
        return vec![];
    };
    let mut words = vec![base_name(first)];
    let mut skip = false;
    for word in args {
        if std::mem::take(&mut skip) {
            continue;
        }
        if word.starts_with('-') {
            skip = words == ["git"]
                && matches!(
                    word.as_str(),
                    "-C" | "-c" | "--git-dir" | "--work-tree" | "--namespace" | "--exec-path"
                );
            continue;
        }
        words.push(word.clone());
    }
    words
}

struct Commands<'a> {
    rules: &'a V,
    tree: &'a Tree,
    registered: &'a [Vec<String>],
}
impl Commands<'_> {
    fn judge(&self, base: &Path, text: &str) -> Result<Verdict> {
        let parsed = shell::parse(text);
        let mut worst: Option<Verdict> = None;
        let mut keep = |v: Verdict| {
            // 结果同级时，具体依据优先于「未登记」，避免联网命令被登记放行。
            if worst.as_ref().is_none_or(|w| {
                v.outcome > w.outcome
                    || v.outcome == w.outcome
                        && w.rule == "unregistered"
                        && v.rule != "unregistered"
            }) {
                worst = Some(v);
            }
        };
        for argv in &parsed.commands {
            keep(self.one(base, argv, parsed.plain)?);
        }
        let worst = match worst {
            Some(v) => v,
            None => verdict(self.rules, "unregistered", "command", "空命令".into())?,
        };
        if worst.outcome == Outcome::Allow && !base.starts_with(&self.tree.real) {
            return verdict(self.rules, "outside-cwd", "command", worst.target);
        }
        Ok(worst)
    }
    fn one(&self, base: &Path, argv: &[String], plain: bool) -> Result<Verdict> {
        let rules = self.rules;
        let words = program(rules, argv);
        let name = words.first().cloned().unwrap_or_default();
        let from = argv
            .iter()
            .position(|w| base_name(w) == name)
            .map_or(0, |i| i + 1);
        // 跟在敏感选项后的词是取值，不能当作子命令或主机写入记录。
        let taken = |i: usize| i > 0 && !argv[i - 1].contains('=') && redact::flag(&argv[i - 1]);
        let open = words.len() < 2
            || (from..argv.len())
                .find(|i| argv[*i] == words[1])
                .is_some_and(|i| !taken(i));
        let title = || {
            if argv[..from].iter().any(|w| w.contains("://")) {
                return "未识别的程序".into();
            }
            label(if open { &words } else { &words[..1] })
        };
        // 参数形状不限，任一词指向凭据位置就拒绝。选项的取值也一并核对。
        for (i, word) in argv.iter().enumerate() {
            for part in [Some(word.as_str()), word.split_once('=').map(|(_, v)| v)]
                .into_iter()
                .flatten()
            {
                let part = part.trim_start_matches('@');
                // 含变量或通配符时无法定位，后段写明凭据目录即拒绝。
                let tail = format!("{}/", fold(part));
                if part.contains(['$', '*', '?', '[', '{'])
                    && let Some(place) = rules["credentials"]["home"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(V::as_str)
                        .find(|p| tail.contains(&format!("/{p}/")))
                {
                    return verdict(rules, "credential", "credential", place.into());
                }
                if !part.starts_with('-')
                    && let Ok(at) = self.tree.locate(base, part)
                    && self.tree.credential(rules, &at)
                {
                    // 网址和敏感选项的取值并非真实路径，其中可能带有密钥。
                    let target = if taken(i) || redact::valued(word) {
                        title()
                    } else {
                        self.tree.show(&at.plain)
                    };
                    return verdict(rules, "credential", "credential", target);
                }
            }
        }
        if begins(&rules["credentials"]["commands"], &words) {
            return verdict(rules, "credential", "credential", title());
        }
        if begins(&rules["push"], &words) {
            return verdict(rules, "push", "push", "git push".into());
        }
        if begins(&rules["network"], &words) {
            let places = (from..argv.len())
                .filter(|i| !argv[*i].starts_with('-') && !taken(*i))
                .map(|i| argv[i].as_str())
                .collect::<Vec<_>>();
            let target = places
                .iter()
                .find(|w| w.contains("://"))
                .or(places.first().filter(|w| {
                    !matches!(name.as_str(), "git" | "npm" | "pnpm" | "yarn" | "cargo")
                        && !redact::random(w.split('/').next().unwrap_or(w))
                }))
                .and_then(|w| host(w))
                .unwrap_or_else(title);
            return verdict(rules, "network", "network", target);
        }
        // 改变目录、变量或别名后，同一行和同一会话的后续命令都不再是所见的含义。
        if name.is_empty() || listed(&rules["stateful"], &name) {
            return verdict(rules, "shell-state", "command", title());
        }
        if listed(&rules["searchers"], &name) {
            let search = search::arguments(&name, &argv[from..]);
            let mut worst = None;
            for root in &search.roots {
                let next = search::judge(rules, self.tree, base, root, &search.globs)?;
                if worst
                    .as_ref()
                    .is_none_or(|w: &Verdict| next.outcome > w.outcome)
                {
                    worst = Some(next);
                }
            }
            // 没有目录时只处理上一条命令的输出。
            let worst = match worst {
                Some(v) => v,
                None => file(rules, self.tree, base, ".", false)?,
            };
            if worst.outcome == Outcome::Deny
                || plain && search.simple && argv.first() == Some(&name)
            {
                return Ok(worst);
            }
        }
        if plain && argv.first() == Some(&name) && listed(&rules["readers"], &name) {
            let simple = argv[1..]
                .iter()
                .all(|w| !w.starts_with('-') || w[1..].bytes().all(|b| b.is_ascii_alphanumeric()));
            if simple {
                let mut worst = file(rules, self.tree, base, ".", false)?;
                for (i, word) in argv[1..].iter().filter(|w| !w.starts_with('-')).enumerate() {
                    let next = file(rules, self.tree, base, word, false)?;
                    if i == 0 || next.outcome > worst.outcome {
                        worst = next;
                    }
                }
                return Ok(worst);
            }
        }
        let known = rules["commands"]
            .as_array()
            .is_some_and(|v| v.iter().any(|c| *c == json!(argv)))
            || self.registered.iter().any(|c| c == argv);
        let mut target = title();
        // 带路径的程序可能与系统程序同名，记下它的位置。
        if let Some(path) = argv
            .iter()
            .find(|w| shell::system(w).contains('/') && base_name(w) == name)
            && path.len() <= 120
            && !redact::random(path)
            && path
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-+/".contains(&b))
        {
            target = format!("{target} · 程序 {path}");
        }
        // 登记只对工作树根目录有效。子目录可以由普通写入布置成另一个 Git 仓库或项目，
        // 同一条命令会改读其中的配置。根目录缺少 .git 时 Git 也会另找仓库。
        let root = &self.tree.real;
        if base != root || name == "git" && root.join(".git").symlink_metadata().is_err() {
            let rule = if base.starts_with(root) {
                "command-cwd"
            } else {
                "outside-cwd"
            };
            target = format!("{target} · 目录 {}", self.tree.show(base));
            return verdict(rules, rule, "command", target);
        }
        let rule = if plain && known {
            "command"
        } else {
            "unregistered"
        };
        verdict(rules, rule, "command", target)
    }
}

// 日志只写程序和看起来像子命令的词，其余参数可能是正文。
fn label(words: &[String]) -> String {
    let safe = |w: &&String| {
        w.len() <= 40
            && w.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-+".contains(&b))
    };
    let Some(name) = words
        .first()
        .filter(safe)
        .filter(|w| !redact::random(w) && memory::validate(w).is_ok())
    else {
        return "未识别的程序".into();
    };
    let nested = matches!(
        name.as_str(),
        "git" | "gh" | "cargo" | "npm" | "pnpm" | "yarn" | "npx" | "docker" | "brew"
    );
    let sub = words.get(1).filter(|w| {
        nested
            && w.len() <= 20
            && w.bytes()
                .all(|b| b.is_ascii_lowercase() || b == b'-' || b == b':')
    });
    sub.map_or(name.clone(), |sub| format!("{name} {sub}"))
}

fn judge(rules: &V, registered: &[Vec<String>], tree: &Tree, ask: &Ask) -> Result<Verdict> {
    let base = match &ask.cwd {
        Some(cwd) => match tree.locate(&tree.real, cwd) {
            Ok(at) => at.real,
            Err(_) => return verdict(rules, "unknown", "command", "无法解析的工作目录".into()),
        },
        None => tree.real.clone(),
    };
    let commands = Commands {
        rules,
        tree,
        registered,
    };
    let mut worst: Option<Verdict> = None;
    for effect in &ask.effects {
        let next = match effect {
            Effect::Read(path) => file(rules, tree, &base, path, false)?,
            Effect::Search { path, globs } => search::judge(rules, tree, &base, path, globs)?,
            Effect::Write(path) => file(rules, tree, &base, path, true)?,
            Effect::Command(text) => commands.judge(&base, text)?,
            Effect::Network(place) => verdict(
                rules,
                "network",
                "network",
                host(place).unwrap_or_else(|| "未识别的地址".into()),
            )?,
            Effect::Unknown(name) => {
                verdict(rules, "unknown", "unknown", label(&[name.to_owned()]))?
            }
        };
        if worst.as_ref().is_none_or(|w| next.outcome > w.outcome) {
            worst = Some(next);
        }
    }
    match worst {
        Some(v) => Ok(v),
        None => verdict(rules, "unknown", "unknown", "缺少动作内容".into()),
    }
}

fn registered(db: &Db, p: &str) -> Result<Vec<Vec<String>>> {
    let list = rows(
        db,
        "select command from command_rule where project=? and removed is null",
        [p],
    )?;
    Ok(list
        .as_array()
        .ok_or("命令登记无效")?
        .iter()
        .map(|v| {
            v.as_array()
                .map(|words| {
                    words
                        .iter()
                        .filter_map(V::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default()
        })
        .filter(|v: &Vec<String>| !v.is_empty())
        .collect())
}

// 判定的完整范围。许可摘要包含全部字段，任何一项变化都不能沿用旧许可。
pub struct Scope<'a> {
    pub provider: &'a str,
    pub project: &'a str,
    pub task: &'a str,
    pub revision: i64,
    pub attempt: &'a str,
    pub worktree: &'a Path,
    pub control: i64,
    pub expires: i64,
}
pub struct Decision {
    pub verdict: Verdict,
    pub seq: i64,
    pub permit: Option<String>,
}
impl Scope<'_> {
    fn alive(&self, db: &Db, live: bool) -> Result<Option<(&'static str, &'static str)>> {
        let (rev, _, paused) = board::control(db, self.project)?;
        if paused {
            return Ok(Some(("paused", "项目已暂停")));
        }
        if rev != self.control {
            return Ok(Some(("control", "控制代次已变化，需重新派发")));
        }
        if self.expires <= now() {
            return Ok(Some(("expired", "执行许可已到期")));
        }
        let head: Option<i64> = db
            .query_row(
                "select head_rev from task where project_id=? and task_id=?",
                params![self.project, self.task],
                |r| r.get(0),
            )
            .optional()?;
        if head != Some(self.revision) {
            return Ok(Some(("revision", "任务修订已变化")));
        }
        // 会话演练没有登记尝试，由调用者的 live 核对。已登记的尝试还要核对租约。
        let held: Option<bool> = db
            .query_row(
                "select a.state in ('claimed','running') and a.project_id=?2 and a.task_id=?3 and a.revision=?4
                 and exists(select 1 from lease l where l.attempt_id=a.attempt_id and l.writer_epoch=a.writer_epoch
                 and l.revoked_at is null and l.expires_at>?5) from attempt a where a.attempt_id=?1",
                params![self.attempt, self.project, self.task, self.revision, now()],
                |r| r.get(0),
            )
            .optional()?;
        if !live || held == Some(false) {
            return Ok(Some(("revoked", "执行许可已撤销或失效")));
        }
        Ok(None)
    }
    fn digest(&self, tree: &Tree, ask: &Ask) -> Result<String> {
        Ok(hash(
            json!([
                "action",
                self.provider,
                self.project,
                self.task,
                self.revision,
                self.attempt,
                tree.identity()?,
                self.control,
                ask.digest
            ])
            .to_string(),
        ))
    }

    // 判定、消费许可和写日志在同一事务完成。日志写不进去时不放行。
    pub fn decide(&self, db: &Db, ask: &Ask, live: bool) -> Result<Decision> {
        let tx = rusqlite::Transaction::new_unchecked(db, TransactionBehavior::Immediate)?;
        let deny = |rule: &str, reason: &str, prior: Option<Verdict>| Verdict {
            outcome: Outcome::Deny,
            kind: prior.as_ref().map_or("unknown", |v| v.kind),
            target: prior.map_or_else(|| "未判定".into(), |v| v.target),
            rule: rule.into(),
            reason: reason.into(),
        };
        let mut digest = String::new();
        let mut permit = None;
        let verdict = match (rules(&tx), Tree::open(self.worktree)) {
            (Err(_), _) => deny("rules", REPAIR, None),
            (_, Err(e)) => deny("worktree", &e.to_string(), None),
            (Ok(rules), Ok(tree)) => {
                digest = self.digest(&tree, ask)?;
                let mut v = judge(&rules, &registered(&tx, self.project)?, &tree, ask)?;
                if let Some((rule, reason)) = self.alive(&tx, live)? {
                    v = deny(rule, reason, Some(v));
                } else if v.outcome == Outcome::Ask {
                    permit = consume(&tx, self.project, self.attempt, &digest)?;
                    if permit.is_some() {
                        v.outcome = Outcome::Allow;
                        v.reason = "本人已允许这一次".into();
                    }
                }
                v
            }
        };
        // 规则损坏等情况下没有判出种类，按联网命令从严处理。
        let command = redact::display(ask, !matches!(verdict.kind, "command" | "read"));
        // 看不到完整命令或搜索条件时不提供批准入口，避免批准未展示的内容。
        let approvable = verdict.outcome == Outcome::Ask
            && (command.is_some()
                || !ask.effects.iter().any(|e| {
                    !matches!(e, Effect::Read(_) | Effect::Write(_) | Effect::Network(_))
                }))
            && ask.effects.len() == 1;
        tx.execute(
            "insert into action_log(project,task,revision,attempt,provider,call,kind,target,command,outcome,rule,reason,integrity,control,digest,approvable,permit,created)
             values(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18)",
            params![
                self.project,
                self.task,
                self.revision,
                self.attempt,
                self.provider,
                ask.call,
                verdict.kind,
                verdict.target,
                command,
                verdict.outcome.name(),
                verdict.rule,
                verdict.reason,
                integrity(),
                self.control,
                digest,
                approvable,
                permit,
                now()
            ],
        )?;
        let seq = tx.last_insert_rowid();
        tx.commit()?;
        Ok(Decision {
            verdict,
            seq,
            permit,
        })
    }
}

fn consume(db: &Db, p: &str, attempt: &str, digest: &str) -> Result<Option<String>> {
    let hit: Option<String> = db
        .query_row(
            "select d.decision_id from decision d where d.project_id=?1 and d.attempt_id=?2 and d.action='action'
             and d.target_digest=?3 and d.actor_id='local' and d.revoked_at is null and d.expiry>?4
             and d.control_rev=(select max(control_rev) from control where project_id=?1)
             and not exists(select 1 from decision_use u where u.decision_id=d.decision_id) order by d.rowid limit 1",
            params![p, attempt, digest, now()],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(d) = &hit {
        db.execute(
            "insert into decision_use values(?1,1,?1,?2,'action',null,?3,?4)",
            params![d, p, digest, now()],
        )?;
    }
    Ok(hit)
}

struct Pending {
    task: String,
    attempt: String,
    control: i64,
    digest: String,
    command: Option<String>,
    rule: String,
    expires: i64,
}
// 只有仍在进行的尝试可以批准。已处理过的记录需等执行器重新提出。
fn pending(db: &Db, p: &str, b: &V) -> Result<Pending> {
    let row = db
        .query_row(
            "select l.task,l.attempt,l.control,l.digest,l.command,l.rule,s.expires_at from action_log l
             join task t on t.project_id=l.project and t.task_id=l.task and t.head_rev=l.revision
             join attempt a on a.attempt_id=l.attempt and a.project_id=l.project and a.state in ('claimed','running')
             join lease s on s.attempt_id=a.attempt_id and s.writer_epoch=a.writer_epoch and s.revoked_at is null and s.expires_at>?4
             where l.project=?1 and l.task=?2 and l.seq=?3 and l.approvable=1",
            params![p, field(b, "id", 64)?, b["seq"].as_i64(), now()],
            |r| {
                Ok(Pending {
                    task: r.get(0)?,
                    attempt: r.get(1)?,
                    control: r.get(2)?,
                    digest: r.get(3)?,
                    command: r.get(4)?,
                    rule: r.get(5)?,
                    expires: r.get(6)?,
                })
            },
        )
        .optional()?
        .ok_or("请求已失效，或内容未完整展示，不能批准")?;
    let (rev, _, paused) = board::control(db, p)?;
    if paused || rev != row.control {
        return Err("项目已暂停或控制代次已变化，请等执行器重新请求".into());
    }
    Ok(row)
}
fn command_of(row: &Pending) -> Result<Vec<String>> {
    if row.rule != "unregistered" {
        return Err("只能登记在工作树根目录运行、不联网、不涉及凭据的本地命令".into());
    }
    let mut parsed = shell::parse(row.command.as_deref().ok_or("命令未完整展示，不能登记")?);
    if !parsed.plain || parsed.commands.len() != 1 {
        return Err("只能登记单条命令".into());
    }
    Ok(parsed.commands.remove(0))
}

// 确认内容由库中的记录生成，页面只能指定任务和记录号。
pub fn detail(db: &Db, p: &str, b: &V) -> Result<String> {
    let op = field(b, "op", 16)?;
    if op == "repair" {
        return Ok("恢复内置保护规则，停用其他修订。不改变任务、许可和暂停状态".into());
    }
    if op == "remove" {
        let command: String = db.query_row(
            "select command from command_rule where project=? and id=? and removed is null",
            params![p, b["rule"].as_i64()],
            |r| r.get(0),
        )?;
        return Ok(format!("取消登记命令 {command}"));
    }
    let (kind, target): (String, String) = db.query_row(
        "select kind,target from action_log where project=? and task=? and seq=?",
        params![p, field(b, "id", 64)?, b["seq"].as_i64()],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    if op == "revoke" {
        return Ok(format!("撤销尚未使用的许可 {kind} {target:?}"));
    }
    let row = pending(db, p, b)?;
    // 目标写有运行目录，完整命令另列。
    let text = row
        .command
        .as_deref()
        .map_or(String::new(), |c| format!("，命令 {c:?}"));
    match op {
        "allow" => Ok(format!(
            "允许执行尝试 {} 一次 {kind} {target:?}{text}，摘要 {}",
            row.attempt, row.digest
        )),
        "register" => Ok(format!(
            "在本项目登记命令 {}，以后不再询问",
            json!(command_of(&row)?)
        )),
        _ => Err("无效的规则操作".into()),
    }
}

pub fn write(db: &Db, p: &str, b: &V, receipt: &str) -> Result<V> {
    let op = field(b, "op", 16)?;
    if op == "repair" {
        repair(db)?;
        board::emit_turn(db, p, "policy", p, "已恢复内置保护规则", None)?;
        return Ok(json!({"receipt":receipt}));
    }
    if op == "remove" {
        if db.execute(
            "update command_rule set removed=? where project=? and id=? and removed is null",
            params![now(), p, b["rule"].as_i64()],
        )? != 1
        {
            return Err("命令登记已变化".into());
        }
        board::emit_turn(db, p, "policy", p, "已取消一条命令登记", None)?;
        return Ok(json!({"receipt":receipt}));
    }
    if op == "revoke" {
        // 撤权不要求项目仍在运行，暂停期间也能执行。
        let changed = db.execute(
            "update decision set revoked_at=?1 where action='action' and project_id=?2 and revoked_at is null
             and (attempt_id,target_digest)=(select attempt,digest from action_log where project=?2 and task=?3 and seq=?4)
             and not exists(select 1 from decision_use u where u.decision_id=decision.decision_id)",
            params![now(), p, field(b, "id", 64)?, b["seq"].as_i64()],
        )?;
        if changed == 0 {
            return Err("没有可撤销的许可，可能已使用".into());
        }
        let task = field(b, "id", 64)?;
        board::emit_turn(db, p, "policy", task, "已撤销动作许可", None)?;
        return Ok(json!({"receipt":receipt}));
    }
    require(db)?;
    let row = pending(db, p, b)?;
    let text = match op {
        "allow" => {
            let expiry = row.expires.min(now() + PERMIT);
            if db.execute(
                "insert into decision select ?1,'local',?2,'action',?3,null,attempt_id,?4,bot_ctl_ref,writer_epoch,?5,1,null
                 from attempt where attempt_id=?6 and not exists(select 1 from decision d where d.action='action'
                 and d.target_digest=?3 and d.attempt_id=?6 and d.revoked_at is null and d.expiry>?7
                 and not exists(select 1 from decision_use u where u.decision_id=d.decision_id))",
                params![receipt, p, row.digest, row.control, expiry, row.attempt, now()],
            )? != 1
            {
                return Err("该动作已有未使用的许可".into());
            }
            "已允许一次动作，等待执行器重新请求"
        }
        "register" => {
            let argv = json!(command_of(&row)?).to_string();
            db.execute(
                "insert into command_rule(project,command,source,added) values(?,?,?,?)",
                params![p, argv, receipt, now()],
            )
            .map_err(|_| "命令已登记")?;
            "已登记一条命令"
        }
        _ => return Err("无效的规则操作".into()),
    };
    board::emit_turn(db, p, "policy", &row.task, text, None)?;
    Ok(json!({"receipt":receipt}))
}

fn repair(db: &Db) -> Result<()> {
    for (name, scope, digest) in built() {
        db.execute(
            "delete from policy where policy_id=? and revision<>1",
            [name],
        )?;
        db.execute(
            "insert into policy values(?1,1,'built-in',?2,?3,1) on conflict(policy_id,revision) do update
             set source=excluded.source,protected_scope=excluded.protected_scope,integrity=excluded.integrity,enabled=1",
            params![name, scope, digest],
        )?;
    }
    if !super::intact(db)? {
        return Err("本机身份记录异常，恢复规则不能修复，请保留现场".into());
    }
    Ok(())
}

pub fn read(db: &Db, p: &str, b: &V) -> Result<V> {
    let list = rows(
        db,
        "select json_object('seq',l.seq,'revision',l.revision,'attempt',l.attempt,'provider',l.provider,'call',l.call,
         'kind',l.kind,'target',l.target,'command',l.command,'outcome',l.outcome,'rule',l.rule,'reason',l.reason,
         'policy',substr(l.integrity,1,12),'control',l.control,'permit',l.permit,'time',l.created,
         'approvable',l.approvable=1 and exists(select 1 from task t join attempt a on a.task_id=t.task_id
          join lease s on s.attempt_id=a.attempt_id and s.writer_epoch=a.writer_epoch
          where t.task_id=l.task and t.head_rev=l.revision and a.attempt_id=l.attempt and a.state in ('claimed','running')
          and s.revoked_at is null and s.expires_at>?4)
          and exists(select 1 from control c where c.project_id=l.project and c.control_rev=l.control and c.paused=0
          and c.control_rev=(select max(control_rev) from control where project_id=l.project)),
         'granted',exists(select 1 from decision d where d.action='action' and d.attempt_id=l.attempt and d.target_digest=l.digest
          and d.revoked_at is null and d.expiry>?4 and not exists(select 1 from decision_use u where u.decision_id=d.decision_id)))
         from action_log l where l.project=?1 and l.task=?2 and l.seq<?3 order by l.seq desc limit 50",
        params![
            p,
            field(b, "id", 64)?,
            b["before"].as_i64().unwrap_or(i64::MAX),
            now()
        ],
    )?;
    let commands = rows(
        db,
        "select json_object('id',id,'command',json(command),'added',added) from command_rule where project=? and removed is null order by id",
        [p],
    )?;
    Ok(json!({"intact":super::intact(db)?,"log":list,"commands":commands}))
}

#[cfg(test)]
mod tests;
