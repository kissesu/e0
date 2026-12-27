// 运行一条命令：进程收尾、输出截取与脱敏。系统保护见 guard.rs。不涉及项目、任务和数据库。
use super::*;
use std::{
    collections::{BTreeMap, VecDeque},
    ffi::OsString,
    os::unix::{
        ffi::OsStringExt,
        process::{CommandExt, ExitStatusExt},
    },
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    time::Instant,
};

type Start = (u64, u64);
struct Proc {
    pid: i32,
    parent: i32,
    group: i32,
    start: Start,
    zombie: bool,
}

fn query<T>(pid: i32, flavor: libc::c_int) -> Option<T> {
    let mut data = std::mem::MaybeUninit::<T>::zeroed();
    let size = size_of::<T>() as libc::c_int;
    let read = unsafe { libc::proc_pidinfo(pid, flavor, 0, data.as_mut_ptr().cast(), size) };
    // 两种结构都只含整数和字符数组，系统写满后才视为有效。
    (read == size).then(|| unsafe { data.assume_init() })
}
fn proc(pid: i32) -> Option<Proc> {
    let v: libc::proc_bsdinfo = query(pid, libc::PROC_PIDTBSDINFO)?;
    Some(Proc {
        pid,
        parent: v.pbi_ppid as i32,
        group: v.pbi_pgid as i32,
        start: (v.pbi_start_tvsec, v.pbi_start_tvusec),
        zombie: v.pbi_status == libc::SZOMB,
    })
}
fn processes() -> Vec<Proc> {
    let count = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
    let mut pids = vec![0_i32; count.max(0) as usize + 256];
    let size = (pids.len() * size_of::<i32>()) as libc::c_int;
    let count = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), size) };
    pids.truncate(count.max(0) as usize);
    let own = std::process::id() as i32;
    pids.into_iter()
        .filter(|pid| *pid > 1 && *pid != own)
        .filter_map(proc)
        .collect()
}
#[cfg(test)]
pub fn members(group: i32) -> Vec<i32> {
    let list = processes().into_iter().filter(|p| p.group == group);
    list.map(|p| p.pid).collect()
}
fn directory(pid: i32) -> Option<PathBuf> {
    let v: libc::proc_vnodepathinfo = query(pid, libc::PROC_PIDVNODEPATHINFO)?;
    let raw = v.pvi_cdir.vip_path.as_flattened();
    let path = raw
        .iter()
        .take_while(|c| **c != 0)
        .map(|c| *c as u8)
        .collect::<Vec<_>>();
    (!path.is_empty()).then(|| OsString::from_vec(path).into())
}

// 子进程可以另建进程组或会话，因此除本组外，还按父子关系和工作目录登记。
// PID 会复用，任何信号都先核对启动时间。
struct Family {
    leader: i32,
    home: PathBuf,
    members: BTreeMap<i32, Start>,
}
impl Family {
    fn scan(&mut self) {
        let all = processes();
        let live = all
            .iter()
            .map(|p| (p.pid, p.start))
            .collect::<BTreeMap<_, _>>();
        loop {
            let known = self.members.len();
            for p in &all {
                let ours = |pid: i32| self.members.get(&pid);
                let parent = ours(p.parent).is_some_and(|s| live.get(&p.parent) == Some(s));
                let group = p.group == self.leader
                    || ours(p.group).is_some_and(|s| live.get(&p.group).is_none_or(|v| v == s));
                if parent || group {
                    self.members.entry(p.pid).or_insert(p.start);
                }
            }
            if self.members.len() == known {
                break;
            }
        }
    }
    // 仅在收尾时查找脱离父进程、但仍停留在本次检出目录的后台进程。
    fn sweep(&mut self) {
        self.scan();
        for p in processes() {
            if directory(p.pid).is_some_and(|dir| dir.starts_with(&self.home)) {
                self.members.entry(p.pid).or_insert(p.start);
            }
        }
    }
    fn alive(&self) -> Vec<i32> {
        self.members
            .iter()
            .filter(|(pid, start)| proc(**pid).is_some_and(|p| p.start == **start && !p.zombie))
            .map(|(pid, _)| *pid)
            .collect()
    }
    fn signal(&self, signal: i32, group: bool) {
        unsafe {
            if group {
                libc::kill(-self.leader, signal);
            }
            for pid in self.alive() {
                libc::kill(pid, signal);
            }
        }
    }
    // 先请求退出，再强制结束。返回仍未退出的数量。
    fn finish(&mut self, group: bool) -> usize {
        self.sweep();
        if self.alive().is_empty() {
            return 0;
        }
        self.signal(libc::SIGTERM, group);
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(2) && !self.alive().is_empty() {
            thread::sleep(Duration::from_millis(20));
        }
        let start = Instant::now();
        loop {
            self.sweep();
            let left = self.alive().len();
            if left == 0 || start.elapsed() > Duration::from_secs(5) {
                return left;
            }
            self.signal(libc::SIGKILL, group);
            thread::sleep(Duration::from_millis(20));
        }
    }
}

// 服务异常退出后的残留。原进程不再是子进程，只凭启动时间和检出目录认领。
pub fn reap(home: &Path, process: &V) -> bool {
    let leader = process["pid"].as_i64().unwrap_or(0) as i32;
    let start = (
        process["sec"].as_u64().unwrap_or(0),
        process["usec"].as_u64().unwrap_or(0),
    );
    let owned = leader > 1 && proc(leader).is_some_and(|p| p.start == start);
    let mut family = Family {
        leader: if owned { leader } else { -1 },
        home: home.to_owned(),
        members: owned.then_some((leader, start)).into_iter().collect(),
    };
    // 主进程已不在、原组仍有进程时无法确认归属，不发送信号，也不当作已退出。
    let orphans = !owned && leader > 1 && processes().iter().any(|p| p.group == leader);
    family.finish(owned) == 0 && !orphans
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Stop {
    Timeout,
    Cancel,
}
#[derive(Debug)]
pub struct Exit {
    pub code: Option<i32>,
    pub signal: Option<i32>,
    pub elapsed: i64,
    pub stop: Option<Stop>,
    pub leftover: usize,
}

// 只查询是否退出而不回收，保证收尾前进程组编号不会被复用。
fn exited(pid: i32) -> Result<bool> {
    let mut info = std::mem::MaybeUninit::<libc::siginfo_t>::zeroed();
    let options = libc::WEXITED | libc::WNOHANG | libc::WNOWAIT;
    if unsafe { libc::waitid(libc::P_PID, pid as _, info.as_mut_ptr(), options) } != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(unsafe { info.assume_init() }.si_pid == pid)
}

pub struct Watch<'a> {
    pub guard: &'a Guard,
    pub home: &'a Path,
    pub limit: Duration,
    pub stopped: &'a dyn Fn() -> bool,
    pub started: &'a dyn Fn(V),
}
pub fn supervise(
    mut command: Command,
    watch: &Watch,
    mut sink: impl FnMut(&[u8]) + Send + 'static,
) -> Result<Exit> {
    let (mut reader, writer) = std::io::pipe()?;
    command
        .stdin(Stdio::null())
        .stdout(writer.try_clone()?)
        .stderr(writer);
    // 独立会话同时带来独立进程组，命令也不能占用启动服务的终端。
    // 服务自身的 umask 更严，恢复为终端常见值，避免改变测试结果。
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() == -1 {
                return Err(std::io::Error::last_os_error());
            }
            libc::umask(0o022);
            Ok(())
        });
    }
    let start = Instant::now();
    let mut child = command.spawn()?;
    // 关闭本进程持有的写端，命令全部退出后读取才会结束。
    drop(command);
    let (done, closed) = mpsc::channel();
    thread::spawn(move || {
        let mut buffer = [0_u8; 16384];
        while let Ok(n) = reader.read(&mut buffer) {
            if n == 0 {
                break;
            }
            sink(&buffer[..n]);
        }
        let _ = done.send(());
    });
    let pid = child.id() as i32;
    let identity = proc(pid).map(|p| p.start).unwrap_or_default();
    (watch.started)(json!({"pid":pid,"sec":identity.0,"usec":identity.1}));
    let mut family = Family {
        leader: pid,
        home: watch.home.to_owned(),
        members: BTreeMap::from([(pid, identity)]),
    };
    let mut scanned = Instant::now();
    let stop = loop {
        match exited(pid) {
            Ok(false) => {}
            // 查询失败时按结束处理，由下方收尾和回收给出真实状态。
            Ok(true) | Err(_) => break None,
        }
        if (watch.stopped)() {
            break Some(Stop::Cancel);
        }
        if start.elapsed() >= watch.limit {
            break Some(Stop::Timeout);
        }
        if scanned.elapsed() > Duration::from_millis(200) {
            family.scan();
            scanned = Instant::now();
        }
        thread::sleep(Duration::from_millis(15));
    };
    let elapsed = start.elapsed().as_millis() as i64;
    let mut leftover = family.finish(true);
    // 进程清单查不到时也不能留下主进程，直接按进程组强制结束。
    while !exited(pid).unwrap_or(true) {
        unsafe {
            libc::kill(-pid, libc::SIGKILL);
        }
        thread::sleep(Duration::from_millis(10));
    }
    // 进程清单可能受限，回收主进程前再对整组发送一次，此时组编号还不会被复用。
    unsafe {
        libc::kill(-pid, libc::SIGKILL);
    }
    let status = child.wait()?;
    // 两项都确认后才算全部退出：没有带本次标记的进程，整组也已不存在。
    let group = || workspace::probe_group(pid);
    if watch.guard.stop().is_err()
        || workspace::confirm_group_exit(workspace::GROUP_EXIT, group).is_err()
    {
        leftover = leftover.max(1);
    }
    if closed.recv_timeout(Duration::from_secs(3)).is_err() {
        leftover = leftover.max(1);
    }
    Ok(Exit {
        code: status.code(),
        signal: status.signal(),
        elapsed,
        stop,
        leftover,
    })
}

// 与执行器共用同一份系统保护，命令、登录 Shell 和它们的全部子进程都在其中运行。
pub enum Guard {
    Sandbox(crate::guard::Guard),
    // 沙箱不能嵌套。只有常规测试自身已在沙箱内时才不再套一层，产品和原生验收都没有这个分支。
    #[cfg(all(test, not(feature = "native-acceptance")))]
    Nested,
}
impl Guard {
    pub fn command(&self, program: &str) -> Command {
        match self {
            Self::Sandbox(guard) => guard.command(Path::new(program)),
            #[cfg(all(test, not(feature = "native-acceptance")))]
            Self::Nested => Command::new(program),
        }
    }
    // 另建会话、清空环境并离开检出目录的后代仍带着本次标记，按标记结束。
    fn stop(&self) -> Result<()> {
        match self {
            Self::Sandbox(guard) => guard.stop(),
            #[cfg(all(test, not(feature = "native-acceptance")))]
            Self::Nested => Ok(()),
        }
    }
}
// 每次运行前实测：系统目标确实受保护，列出的普通目录确实可写。任一不符都不运行项目命令。
pub fn guard(key: &str, ordinary: &[&Path]) -> Result<Guard> {
    let guard = crate::guard::Guard::new(key)?;
    let checked = guard.check(ordinary);
    #[cfg(all(test, not(feature = "native-acceptance")))]
    if crate::guard::nested()
        && checked
            .as_ref()
            .err()
            .is_none_or(|e| crate::guard::blocked(&e.to_string()))
    {
        return Ok(Guard::Nested);
    }
    checked?;
    Ok(Guard::Sandbox(guard))
}

pub struct Env {
    pub vars: Vec<(String, String)>,
    pub hidden: Vec<(String, String)>,
    pub missing: Vec<String>,
}
const LOCATIONS: [&str; 11] = [
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "CARGO_HOME",
    "RUSTUP_HOME",
    "PNPM_HOME",
    "VOLTA_HOME",
    "NVM_DIR",
    "JAVA_HOME",
    "GOPATH",
    "DEVELOPER_DIR",
];

fn login_shell() -> String {
    let shell = env::var("SHELL").unwrap_or_default();
    if !cfg!(test) && shell.starts_with('/') && Path::new(&shell).is_file() {
        shell
    } else {
        "/bin/sh".into()
    }
}
// 从 Finder 启动的应用拿不到终端里的 PATH 和变量，因此读取一次本人登录 Shell 的环境。
// 只取 PATH、工具位置和已登记的名称，其余内容不离开这个函数。
fn terminal(guard: &Guard, tree: &Path, base: &[(String, String)]) -> BTreeMap<String, String> {
    const MARK: &str = "e0-environment";
    let mut command = guard.command(&login_shell());
    command
        .env_clear()
        .envs(base.iter().cloned())
        .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
        .args([
            "-i",
            "-l",
            "-c",
            &format!("/usr/bin/printf '{MARK}\\0'; /usr/bin/env -0; /usr/bin/printf '{MARK}\\0'"),
        ])
        .current_dir(tree);
    let raw = Arc::new(Mutex::new(Vec::new()));
    let sink = raw.clone();
    let exit = supervise(
        command,
        &Watch {
            guard,
            home: tree,
            limit: Duration::from_secs(10),
            stopped: &|| false,
            started: &|_| {},
        },
        move |data| {
            let mut raw = sink.lock().unwrap();
            if raw.len() < 1 << 20 {
                raw.extend_from_slice(data);
            }
        },
    );
    if exit.is_err() {
        return BTreeMap::new();
    }
    let raw = raw.lock().unwrap();
    raw.split(|b| *b == 0)
        .skip_while(|v| !v.ends_with(MARK.as_bytes()))
        .skip(1)
        .take_while(|v| *v != MARK.as_bytes())
        .filter_map(|v| {
            let (name, value) = std::str::from_utf8(v).ok()?.split_once('=')?;
            Some((name.to_owned(), value.to_owned()))
        })
        .collect()
}

pub fn environment(guard: &Guard, tree: &Path, home: &Path, names: &[String]) -> Result<Env> {
    let text = |path: &Path| path.to_str().map(str::to_owned).ok_or("路径编码无效");
    let user = accounts::username()?;
    let mut vars = vec![
        ("HOME".to_owned(), text(home)?),
        ("USER".to_owned(), user.clone()),
        ("LOGNAME".to_owned(), user),
        ("SHELL".to_owned(), login_shell()),
        ("TMPDIR".to_owned(), text(&env::temp_dir())?),
        ("TERM".to_owned(), "dumb".to_owned()),
    ];
    let terminal = terminal(guard, tree, &vars);
    let find = |name: &str| terminal.get(name).cloned().or_else(|| env::var(name).ok());
    let mut dirs = Vec::<PathBuf>::new();
    let installed = [
        ".cargo/bin",
        ".local/bin",
        ".volta/bin",
        ".bun/bin",
        "Library/pnpm",
    ]
    .map(|name| home.join(name));
    let system = [
        "/opt/homebrew/bin",
        "/usr/local/bin",
        "/usr/bin",
        "/bin",
        "/usr/sbin",
        "/sbin",
    ]
    .map(PathBuf::from);
    let shell = terminal.get("PATH").cloned().unwrap_or_default();
    let own = env::var_os("PATH").unwrap_or_default();
    for dir in env::split_paths(&shell)
        .chain(env::split_paths(&own))
        .chain(installed)
        .chain(system)
    {
        if dir.is_absolute() && !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    let path = env::join_paths(dirs)?;
    vars.push((
        "PATH".into(),
        path.into_string().map_err(|_| "PATH 编码无效")?,
    ));
    for name in LOCATIONS {
        if let Some(value) = find(name) {
            vars.push((name.into(), value));
        }
    }
    if !vars.iter().any(|(name, _)| name == "LANG") {
        vars.push(("LANG".into(), "en_US.UTF-8".into()));
    }
    let (mut hidden, mut missing) = (vec![], vec![]);
    for name in names {
        let Some(value) = find(name) else {
            missing.push(name.clone());
            continue;
        };
        // 短的普通取值（如 true）不隐藏，避免把无关输出全部替换。
        let upper = name.to_ascii_uppercase();
        let sensitive = [
            "KEY",
            "TOKEN",
            "SECRET",
            "PASS",
            "PWD",
            "AUTH",
            "CREDENTIAL",
        ]
        .iter()
        .any(|word| upper.contains(word));
        if value.len() >= if sensitive { 4 } else { 8 } {
            hidden.push((name.clone(), value.clone()));
        }
        vars.retain(|(known, _)| known != name);
        vars.push((name.clone(), value));
    }
    // 先替换较长的取值，避免一个凭据包含另一个时留下残段。
    hidden.sort_by_key(|(_, value)| std::cmp::Reverse(value.len()));
    Ok(Env {
        vars,
        hidden,
        missing,
    })
}

// 常见凭据格式。登记变量的取值另按原文替换。
pub fn scrub(text: &str) -> String {
    const HIDDEN: &str = "[已隐藏凭据]";
    const PREFIXES: [&str; 14] = [
        "ghp_",
        "gho_",
        "ghu_",
        "ghs_",
        "ghr_",
        "github_pat_",
        "glpat-",
        "sk-",
        "AKIA",
        "ASIA",
        "AIza",
        "xoxb-",
        "xoxp-",
        "npm_",
    ];
    let word = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-');
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let mut bearer = false;
    while let Some(first) = rest.chars().next() {
        // PEM 和 PGP 的标题都写明内容类型，只隐藏私钥，证书和公钥照常显示。
        let kind = rest
            .strip_prefix("-----BEGIN ")
            .and_then(|v| v.lines().next()?.split_once("-----"))
            .map(|(kind, _)| kind);
        if kind.is_some_and(|kind| kind.contains("PRIVATE KEY")) {
            out.push_str(HIDDEN);
            let end = rest
                .find("-----END ")
                .and_then(|at| Some(at + rest[at..].find('\n')?));
            rest = &rest[end.unwrap_or(rest.len())..];
            continue;
        }
        if let Some(tail) = rest.strip_prefix("://") {
            out.push_str("://");
            let end = tail
                .find(|c: char| c.is_whitespace() || matches!(c, '/' | '"' | '\''))
                .unwrap_or(tail.len());
            rest = match tail[..end].rfind('@') {
                Some(at) if tail[..at].contains(':') => {
                    out.push_str(HIDDEN);
                    &tail[at..]
                }
                _ => tail,
            };
            continue;
        }
        if !word(first) {
            out.push(first);
            bearer &= first.is_whitespace();
            rest = &rest[first.len_utf8()..];
            continue;
        }
        let end = rest.find(|c: char| !word(c)).unwrap_or(rest.len());
        let token = &rest[..end];
        // 要求含数字，避免把 npm_config_registry 之类的普通名称当作凭据。
        let random = |v: &str| v.len() >= 16 && v.bytes().any(|c| c.is_ascii_digit());
        let secret = PREFIXES
            .iter()
            .any(|v| token.strip_prefix(v).is_some_and(random));
        if secret || bearer && random(token) {
            out.push_str(HIDDEN);
            // 令牌可能由点号、斜线分段，直到空白或引号都算同一段。
            let end = rest
                .find(|c: char| !word(c) && !matches!(c, '.' | '+' | '/' | '='))
                .unwrap_or(rest.len());
            rest = &rest[end..];
        } else {
            out.push_str(token);
            rest = &rest[end..];
        }
        bearer = token.eq_ignore_ascii_case("bearer");
    }
    out
}

// 去掉终端控制序列，页面按纯文本显示。
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.next_if_eq(&'[').is_some() {
                for c in chars.by_ref() {
                    if ('@'..='~').contains(&c) {
                        break;
                    }
                }
            }
        } else if !c.is_control() || matches!(c, '\n' | '\t') {
            out.push(c);
        } else if c == '\r' && chars.peek() != Some(&'\n') {
            out.push('\n');
        }
    }
    out
}

// 从测试工具的逐项结果识别失败名称，只用于和同一命令的基线结果比较，不决定是否通过。
fn failure(line: &str) -> Option<String> {
    let line = line.trim();
    let name = if let Some(name) = line
        .strip_prefix("test ")
        .and_then(|v| v.strip_suffix(" ... FAILED"))
    {
        name
    } else if let Some(name) = line.strip_prefix("not ok ") {
        if name.contains("# TODO") || name.contains("# SKIP") {
            return None;
        }
        name.trim_start_matches(|c: char| c.is_ascii_digit())
            .trim_start_matches([' ', '-'])
    } else if let Some(name) = ["✖ ", "✕ ", "× ", "✗ "]
        .iter()
        .find_map(|v| line.strip_prefix(v))
    {
        // 汇总行不是用例名称。
        if name.starts_with("failing tests") {
            return None;
        }
        name
    } else if let Some(name) = line
        .strip_prefix("FAILED ")
        .filter(|v| v.contains("::") || v.contains(".py"))
    {
        name.split(" - ").next()?
    } else if let Some(name) = line.strip_prefix("--- FAIL: ") {
        name
    } else {
        line.strip_prefix("Test Case '")?.split_once("' failed")?.0
    };
    // 每次耗时不同，不属于名称。
    let name = name.trim();
    let name = match name.rsplit_once(" (") {
        Some((head, time))
            if time.ends_with("s)") && time.starts_with(|c: char| c.is_ascii_digit()) =>
        {
            head
        }
        _ => name,
    };
    (!name.is_empty()).then(|| name.chars().take(300).collect())
}

pub const NAMES: usize = 300;

// Node 的定位是 文件:行:列。各次检出目录不同，行列也会随编辑漂移，只保留仓库内相对路径。
fn test_file<'a>(raw: &'a str, tree: &Path) -> Option<&'a str> {
    let mut parts = raw.trim().trim_matches(['\'', '"']).rsplitn(3, ':');
    parts.next()?.parse::<usize>().ok()?;
    parts.next()?.parse::<usize>().ok()?;
    let path = Path::new(parts.next()?);
    let path = if path.is_absolute() {
        path.strip_prefix(tree).ok()?
    } else {
        path.strip_prefix(".").unwrap_or(path)
    };
    if path
        .components()
        .any(|p| p == std::path::Component::ParentDir)
    {
        return None;
    }
    path.to_str().filter(|s| !s.is_empty())
}

// 流式接收全部输出。内存只留首尾两段，摘要、长度和失败名称按完整输出计算。
pub struct Capture {
    limit: usize,
    margin: usize,
    head: Vec<u8>,
    tail: VecDeque<u8>,
    line: Vec<u8>,
    digest: Sha256,
    total: usize,
    failures: Vec<String>,
    tree: PathBuf,
    tap_indent: Option<usize>,
    spec_file: Option<String>,
}
pub struct Captured {
    pub text: String,
    pub bytes: usize,
    pub digest: String,
    pub truncated: bool,
    pub failures: Vec<String>,
}
impl Capture {
    pub fn new(limit: usize, hidden: &[(String, String)]) -> Self {
        // 多留一段，避免凭据恰好跨过截断处而漏掉替换。
        let margin = hidden
            .iter()
            .map(|(_, value)| value.len())
            .max()
            .unwrap_or(0)
            .max(1024);
        Self {
            limit,
            margin,
            head: vec![],
            tail: VecDeque::new(),
            line: vec![],
            digest: Sha256::new(),
            total: 0,
            failures: vec![],
            tree: PathBuf::new(),
            tap_indent: None,
            spec_file: None,
        }
    }
    pub fn in_tree(mut self, tree: &Path) -> Self {
        self.tree = tree.to_owned();
        self
    }
    fn finish_line(&mut self) {
        let line = plain(&String::from_utf8_lossy(&self.line));
        self.line.clear();
        for raw in line.lines() {
            let text = raw.trim_start();
            let indent = raw.len() - text.len();
            // TAP 的 location 位于 not ok 之后的诊断块，不能拿堆栈或断言正文中的位置。
            if let Some(field) = self.tap_indent {
                if indent < field || text == "..." {
                    self.tap_indent = None;
                } else if indent == field
                    && let Some(location) = text.strip_prefix("location:")
                    && let Some(file) = test_file(location, &self.tree)
                    && let Some(name) = self.failures.last_mut()
                {
                    *name = format!("{file} · {name}");
                    self.tap_indent = None;
                    continue;
                }
            }
            let location = self.spec_file.take();
            if let Some(file) = text
                .strip_prefix("test at ")
                .and_then(|v| test_file(v, &self.tree))
            {
                self.spec_file = Some(file.to_owned());
                continue;
            }
            let Some(name) = failure(text) else { continue };
            // Node spec 在末尾逐项重印失败，这里只补文件信息，避免把摘要再计一次。
            if let Some(file) = location
                && let Some(entry) = self.failures.iter_mut().find(|v| **v == name)
            {
                *entry = format!("{file} · {name}");
            } else if self.failures.len() < NAMES {
                self.tap_indent = text.starts_with("not ok ").then_some(indent + 2);
                self.failures.push(name);
            }
        }
    }
    pub fn push(&mut self, data: &[u8]) {
        self.digest.update(data);
        self.total += data.len();
        let room = (self.limit / 4 + self.margin).saturating_sub(self.head.len());
        let (head, tail) = data.split_at(room.min(data.len()));
        self.head.extend_from_slice(head);
        self.tail.extend(tail);
        let keep = self.limit - self.limit / 4 + self.margin;
        let drop = self.tail.len().saturating_sub(keep);
        self.tail.drain(..drop);
        for part in data.split_inclusive(|b| *b == b'\n') {
            if self.line.len() < 4096 {
                self.line.extend_from_slice(part);
            }
            if part.ends_with(b"\n") {
                self.finish_line();
            }
        }
    }
    pub fn take(&mut self, hidden: &[(String, String)]) -> Captured {
        self.finish_line();
        let clean = |raw: &[u8]| {
            let mut text = plain(&String::from_utf8_lossy(raw));
            for (name, value) in hidden {
                text = text.replace(value.as_str(), &format!("[已隐藏 {name}]"));
            }
            scrub(&text)
        };
        let tail = Vec::from(std::mem::take(&mut self.tail));
        let mut head = std::mem::take(&mut self.head);
        let lost = head.len() + tail.len() < self.total;
        let mut truncated = lost;
        let text = if lost {
            let (head, tail) = (clean(&head), clean(&tail));
            // 尾段开头可能是半截凭据，连同余量一起丢弃。
            let tail = &tail[tail.ceil_char_boundary(self.margin.min(tail.len()))..];
            join(&head, tail, self.limit, self.total)
        } else {
            head.extend(tail);
            let text = clean(&head);
            truncated = text.len() > self.limit;
            if truncated {
                join(&text, &text, self.limit, self.total)
            } else {
                text
            }
        };
        let mut failures: Vec<_> = std::mem::take(&mut self.failures)
            .into_iter()
            .map(|name| clean(name.as_bytes()).chars().take(300).collect::<String>())
            .collect();
        failures.sort();
        Captured {
            text,
            bytes: self.total,
            digest: format!("{:x}", std::mem::take(&mut self.digest).finalize()),
            truncated,
            failures,
        }
    }
}
fn join(head: &str, tail: &str, limit: usize, total: usize) -> String {
    let head = &head[..head.floor_char_boundary(limit / 4)];
    let tail = &tail[tail.ceil_char_boundary(tail.len().saturating_sub(limit - limit / 4))..];
    format!("{head}\n…… 输出共 {total} 字节，中间部分已省略 ……\n{tail}")
}
