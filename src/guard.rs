// macOS 系统保护。两家执行器、项目命令及其全部子进程共用这一份规则，由内核按真实目标执行。
// 默认放行，只拦系统级文件、系统级配置和离开隔离的途径。普通目录无需登记。
use super::*;
use std::{
    ffi::CString,
    process::{Command, Stdio},
    time::Instant,
};

const TOOL: &str = "/usr/bin/sandbox-exec";
const DAEMONS: &str = "/Library/LaunchDaemons";
pub const FAULT: &str = "系统保护未生效，已停止执行";

// 系统组件与全机配置。/usr/local、/opt、/Applications、/private/var/folders、
// /private/var/tmp、/private/tmp 和用户目录不在其中。
pub(crate) const SYSTEM: [&str; 94] = [
    "/usr",
    "/bin",
    "/sbin",
    "/private/etc",
    "/private/tftpboot",
    "/private/var/OOPJit",
    "/private/var/agentx",
    "/private/var/at",
    "/private/var/audit",
    "/private/var/backups",
    "/private/var/boot",
    "/private/var/containers",
    "/private/var/db",
    "/private/var/dextcores",
    "/private/var/dirs_cleaner",
    "/private/var/empty",
    "/private/var/install",
    "/private/var/jabberd",
    "/private/var/lib",
    "/private/var/log",
    "/private/var/logs",
    "/private/var/ma",
    "/private/var/mail",
    "/private/var/msgs",
    "/private/var/netboot",
    "/private/var/networkd",
    "/private/var/protected",
    "/private/var/root",
    "/private/var/rpc",
    "/private/var/run",
    "/private/var/select",
    "/private/var/sntpd",
    "/private/var/spool",
    "/private/var/vm",
    "/private/var/yp",
    "/Applications/Safari.app",
    "/Library/Apple",
    "/Library/Application Support/Apple",
    "/Library/Application Support/App Store",
    "/Library/Application Support/BTServer",
    "/Library/Application Support/CrashReporter",
    "/Library/Application Support/livefsd",
    "/Library/AppStore",
    "/Library/Audio/MIDI Drivers",
    "/Library/Audio/Plug-Ins/HAL",
    "/Library/AutoBugCapture",
    "/Library/Bluetooth",
    "/Library/Catacomb",
    "/Library/ColorSync",
    "/Library/Components",
    "/Library/CoreAnalytics",
    "/Library/CoreMediaIO",
    "/Library/DirectoryServices",
    "/Library/Displays",
    "/Library/DriverExtensions",
    "/Library/Extensions",
    "/Library/Filesystems",
    "/Library/Frameworks/iTunesLibrary.framework",
    "/Library/GPUBundles",
    "/Library/Graphics",
    "/Library/Image Capture",
    "/Library/InstallerSandboxes",
    "/Library/KernelCollections",
    "/Library/Keychains",
    "/Library/LaunchAgents",
    "/Library/LaunchDaemons",
    "/Library/Managed Preferences",
    "/Library/OpenDirectory",
    "/Library/OSAnalytics",
    "/Library/PreferencePanes",
    "/Library/Preferences",
    "/Library/Printers",
    "/Library/PrivilegedHelperTools",
    "/Library/QuickLook",
    "/Library/Receipts",
    "/Library/Sandbox",
    "/Library/Screen Savers",
    "/Library/ScriptingAdditions",
    "/Library/Security",
    "/Library/StagedDriverExtensions",
    "/Library/StagedExtensions",
    "/Library/StartupItems",
    "/Library/SystemExtensions",
    "/Library/SystemMigration",
    "/Library/SystemProfiler",
    "/Library/Trial",
    "/Library/Updates",
    "/Library/User Pictures",
    "/Library/User Template",
    "/Library/WebServer",
    "/Library/Internet Plug-Ins",
    "/Library/Input Methods",
    // 系统更新的暂存区，只在数据卷根目录下。
    "/MobileSoftwareUpdate",
    "/macOS Install Data",
];
// 上述目录的上级。移走上级等于移走其中的系统内容，因此只禁止移走或删除目录本身，里面的其他内容不受影响。
pub(crate) fn parents() -> std::collections::BTreeSet<&'static str> {
    SYSTEM
        .iter()
        .flat_map(|path| Path::new(*path).ancestors().skip(1))
        .filter(|path| path.parent().is_some())
        .filter_map(Path::to_str)
        .collect()
}
// 数据卷的另一条路径指向同一批文件，两处写同样的规则。/System 含数据卷自身，单独处理，见 profile。
const DATA: &str = "/System/Volumes/Data";
const WRITES: &str = "file-write* file-link file-clone file-mount file-unmount";
// 会取得管理员身份，或转由系统服务改动隐私授权的程序。文件模式另拦其他带 setuid 的程序。
const ELEVATE: [&str; 12] = [
    "/usr/bin/sudo",
    "/usr/bin/su",
    "/usr/bin/login",
    "/usr/bin/newgrp",
    "/usr/bin/crontab",
    "/usr/bin/at",
    "/usr/bin/atq",
    "/usr/bin/atrm",
    "/usr/bin/batch",
    "/usr/libexec/authopen",
    "/usr/libexec/security_authtrampoline",
    "/usr/bin/tccutil",
];
// 唯一不带沙箱运行的程序。它带 setuid，在沙箱内启动不了，而项目脚本常用。
// 停止时按沙箱标记找不到它，因此只能是输出一次就退出、不能启动其他程序的查询。
// top、traceroute 等会持续运行，不能加进来。
const QUERY: &str = "/bin/ps";
// 由隔离外的系统服务代为执行的途径：launchd 任务、打开应用、控制其他应用、管理员授权。
const SERVICES: [&str; 4] = [
    "job-creation",
    "lsopen",
    "appleevent-send",
    "authorization-right-obtain",
];
// 偏好服务在隔离外代写文件。调用者允许写偏好，或对目标文件有写权限，它就会动手，
// 而「默认放行」已包含前者，系统目录也因此能被它改动。
// 断开后系统库改在本进程内直接读写偏好文件，由内核按真实目标判断，普通目录和用户偏好照常可写。
const PREFERENCES: [&str; 2] = ["com.apple.cfprefsd.agent", "com.apple.cfprefsd.daemon"];
// 启动后逐项向内核核对。都是只读查询，不接触目标。
const SAMPLES: [&str; 12] = [
    "/System",
    "/System/Library/CoreServices/SystemVersion.plist",
    "/usr/bin/true",
    "/private/etc/hosts",
    "/private/var/db",
    "/Library/LaunchDaemons",
    "/Library/Preferences",
    "/Library/PrivilegedHelperTools",
    "/System/Volumes/Data/private/etc/hosts",
    "/System/Volumes/Data/System",
    "/System/Volumes/Data/System/Library",
    "/System/Volumes/Data/System/Library/AssetsV2",
];

unsafe extern "C" {
    fn sandbox_check(
        pid: libc::pid_t,
        action: *const libc::c_char,
        kind: libc::c_int,
        ...
    ) -> libc::c_int;
    static SANDBOX_CHECK_NO_REPORT: libc::c_int;
}

enum Target<'a> {
    Any,
    Path(&'a str),
    Service(&'a str),
}
// 查询内核会不会拦下某个进程的动作。只反映沙箱，不含文件权限等平台限制。
fn denied(pid: i32, action: &str, target: Target<'_>) -> Result<bool> {
    let action = CString::new(action)?;
    let (kind, name) = match target {
        Target::Any => (0, None),
        Target::Path(p) => (1, Some(CString::new(p)?)),
        Target::Service(s) => (2, Some(CString::new(s)?)),
    };
    let result = unsafe {
        let kind = kind | SANDBOX_CHECK_NO_REPORT;
        match &name {
            Some(name) => sandbox_check(pid, action.as_ptr(), kind, name.as_ptr()),
            None => sandbox_check(pid, action.as_ptr(), kind),
        }
    };
    match result {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err("无法查询系统保护状态".into()),
    }
}

fn fault(reason: &str, fix: &str) -> Box<dyn std::error::Error> {
    format!("{FAULT}。{reason}。{fix}").into()
}
pub fn blocked(reason: &str) -> bool {
    reason.starts_with(FAULT)
}

fn quote(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}
fn filters(kind: &str, names: impl IntoIterator<Item = impl AsRef<str>>) -> String {
    names
        .into_iter()
        .map(|n| format!(" ({kind} {})", quote(n.as_ref())))
        .collect()
}
fn both<'a>(paths: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    paths
        .into_iter()
        .flat_map(|p| [p.to_owned(), format!("{DATA}{p}")])
        .collect()
}

// 本机已安装的特权助手以管理员身份运行，且不一定核对调用者，按其登记的服务名和套接字拦截。
#[derive(Default)]
struct Helpers {
    services: Vec<String>,
    sockets: Vec<String>,
}
fn strings(v: &V, key: &str, out: &mut Vec<String>) {
    match v {
        V::Object(map) => {
            for (k, v) in map {
                if k == key && v.is_string() {
                    out.extend(v.as_str().map(str::to_owned));
                }
                strings(v, key, out);
            }
        }
        V::Array(list) => list.iter().for_each(|v| strings(v, key, out)),
        _ => {}
    }
}
fn helpers(dir: &Path) -> Result<Helpers> {
    let mut found = Helpers::default();
    let list = match fs::read_dir(dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(found),
        list => list?,
    };
    for entry in list {
        let path = entry?.path();
        let Some(name) = path
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_suffix(".plist"))
        else {
            continue;
        };
        // 文件不可读或没有登记服务时，仍按约定的同名服务拦截。
        found.services.push(name.to_owned());
        for key in ["MachServices", "Sockets"] {
            let output = Command::new("/usr/bin/plutil")
                .args(["-extract", key, "json", "-o", "-", "--"])
                .arg(&path)
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .output()?;
            let Ok(v) = serde_json::from_slice::<V>(&output.stdout) else {
                continue;
            };
            if key == "Sockets" {
                strings(&v, "SockPathName", &mut found.sockets);
            } else if let Some(map) = v.as_object() {
                found.services.extend(map.keys().cloned());
            }
        }
    }
    // 内核按真实路径匹配，/var 等链接先换成实际位置。
    for path in &mut found.sockets {
        for link in ["/var/", "/tmp/", "/etc/"] {
            if path.starts_with(link) {
                path.insert_str(0, "/private");
                break;
            }
        }
    }
    Ok(found)
}

// 后写的规则优先。默认放行，再收回系统目标，最后放开其中属于用户的部分。
fn profile(mark: &str, helpers: &Helpers, system: &[&str]) -> String {
    let mut out = String::from("(version 1)\n(allow default)\n");
    let mut rule = |text: String| {
        out.push_str(&text);
        out.push('\n');
    };
    rule(format!("(deny {WRITES} (subpath \"/System\"))"));
    rule(format!("(allow {WRITES} (subpath {}))", quote(DATA)));
    // 放开数据卷后，收回其中的系统目录。
    rule(format!(
        "(deny {WRITES}{})",
        filters("subpath", [format!("{DATA}/System")])
    ));
    rule(format!(
        "(deny {WRITES}{})",
        filters("subpath", both(system.iter().copied()))
    ));
    rule(format!(
        "(deny {WRITES} (regex #\"^({DATA})?/Library/Application Support/com\\.apple\\.\"))"
    ));
    rule(format!(
        "(allow {WRITES}{})",
        filters("subpath", both(["/usr/local"]))
    ));
    rule(format!(
        "(deny file-write-unlink file-mount{} (literal {}))",
        filters("literal", both(parents())),
        quote(DATA)
    ));
    rule("(deny process-exec* (file-mode #o4000))".into());
    rule(format!(
        "(deny process-exec*{})",
        filters("literal", ELEVATE)
    ));
    rule(format!(
        "(allow process-exec* (literal {}) (with no-sandbox))",
        quote(QUERY)
    ));
    rule(format!("(deny {})", SERVICES.join(" ")));
    rule(format!(
        "(deny mach-lookup{})",
        filters("global-name", PREFERENCES)
    ));
    rule(
        "(deny nvram-set nvram-delete system-kext-load system-kext-unload system-set-time)".into(),
    );
    if !helpers.services.is_empty() {
        rule(format!(
            "(deny mach-lookup{})",
            filters("global-name", &helpers.services)
        ));
    }
    if !helpers.sockets.is_empty() {
        rule(format!(
            "(deny network-outbound{})",
            filters("literal", &helpers.sockets)
        ));
    }
    // 这条规则只用于识别本次执行的进程，见 member。
    rule(format!("(deny mach-lookup (global-name {}))", quote(mark)));
    out
}

pub struct Guard {
    mark: String,
    profile: String,
}
impl Guard {
    pub fn new(key: &str) -> Result<Self> {
        let mark = mark(key);
        let helpers = helpers(Path::new(DAEMONS)).map_err(|e| {
            fault(
                &format!("无法读取系统服务清单：{e}"),
                "核对该目录可以读取后重试",
            )
        })?;
        Ok(Self {
            profile: profile(&mark, &helpers, &SYSTEM),
            mark,
        })
    }
    // 规则随进程树继承，子进程换组、脱离父进程或清空环境都不能退出。
    pub fn command(&self, program: &Path) -> Command {
        #[cfg(all(test, not(feature = "native-acceptance")))]
        if protocol::active() {
            return Command::new(program);
        }
        let mut command = Command::new(TOOL);
        command.args(["-p", &self.profile]).arg(program);
        command
    }
    // 交出正文前核对实际进程：系统目标确实受保护，普通目录确实可写。
    pub fn confirm(&self, pid: u32, ordinary: &[&Path]) -> Result<()> {
        #[cfg(all(test, not(feature = "native-acceptance")))]
        if protocol::active() {
            return Ok(());
        }
        let pid = i32::try_from(pid)?;
        let fix = "请更新 e0 后重试，任务和工作树已保留";
        if !member(pid, &self.mark) {
            return Err(fault("执行进程不在系统保护之内", fix));
        }
        for path in SAMPLES {
            if Path::new(path).exists() && !denied(pid, "file-write-data", Target::Path(path))? {
                return Err(fault(&format!("{path} 仍可修改"), fix));
            }
        }
        for service in SERVICES {
            if !denied(pid, service, Target::Any)? {
                return Err(fault(&format!("系统服务途径 {service} 未拦住"), fix));
            }
        }
        for name in PREFERENCES {
            if !denied(pid, "mach-lookup", Target::Service(name))? {
                return Err(fault(&format!("偏好服务 {name} 仍可代写"), fix));
            }
        }
        for path in ELEVATE {
            if Path::new(path).exists() && !denied(pid, "process-exec*", Target::Path(path))? {
                return Err(fault(&format!("{path} 仍可提权"), fix));
            }
        }
        for path in ordinary {
            let real = path.canonicalize()?;
            let name = real.to_str().ok_or("目录名称无法核对")?;
            if denied(pid, "file-write-data", Target::Path(name))? {
                return Err(fault(&format!("普通目录 {name} 被误拦"), fix));
            }
        }
        Ok(())
    }
    // 用这份规则试运行一次，核对通过后再启动真正的命令。
    pub fn check(&self, ordinary: &[&Path]) -> Result<()> {
        trial(self, ordinary)
    }
    // 结束本次执行的全部进程。确认没有残留才返回成功。
    pub fn stop(&self) -> Result<()> {
        stop(&self.mark)
    }
}

fn mark(key: &str) -> String {
    format!("e0.guard.{key}")
}
// 本次标记被拦、未登记的名称放行，两者同时成立才是本次执行的进程。
// 其他应用的沙箱要么两者都放行，要么两者都拦。
fn member(pid: i32, mark: &str) -> bool {
    let lookup = |name: &str| denied(pid, "mach-lookup", Target::Service(name));
    lookup(mark).unwrap_or(false) && !lookup(&format!("{mark}.other")).unwrap_or(true)
}
fn members(mark: &str) -> Result<Vec<i32>> {
    let mut pids = vec![0_i32; 16384];
    let size = i32::try_from(pids.len() * size_of::<i32>())?;
    let count = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), size) };
    let count = usize::try_from(count).map_err(|_| "无法列出进程")?;
    if count == 0 || count >= pids.len() {
        return Err("无法列出进程".into());
    }
    pids.truncate(count);
    pids.retain(|&pid| pid > 1 && member(pid, mark));
    Ok(pids)
}
fn stop(mark: &str) -> Result<()> {
    let start = Instant::now();
    loop {
        // 结束期间可能又有新的子进程，重复到一个不剩。
        let live = members(mark)?;
        if live.is_empty() {
            return Ok(());
        }
        if start.elapsed() > Duration::from_secs(5) {
            return Err(format!("仍有 {} 个执行进程未退出", live.len()).into());
        }
        for pid in live {
            unsafe {
                libc::kill(pid, libc::SIGKILL);
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
}
// 服务重启后按尝试编号结束上次遗留的进程。
pub fn clear(key: &str) -> Result<()> {
    stop(&mark(key))
}

// e0 自己是否已在某个沙箱内。不带动作的查询只回答这一点。
pub fn nested() -> bool {
    confined(unsafe { libc::getpid() })
}
fn confined(pid: i32) -> bool {
    unsafe { sandbox_check(pid, std::ptr::null(), 0) != 0 }
}

// 派发前试运行一次。不可用时任务停在原处，不进入执行。
pub fn ready(ordinary: &[&Path]) -> Result<()> {
    Guard::new(&id())?.check(ordinary)
}
fn trial(guard: &Guard, ordinary: &[&Path]) -> Result<()> {
    let mut child = guard
        .command(Path::new("/bin/cat"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| {
            fault(
                &format!("无法启动 {TOOL}：{e}"),
                "核对 macOS 系统组件后重试",
            )
        })?;
    let mut input = child.stdin.take().ok_or("缺输入")?;
    let mut line = String::new();
    // 收到回显说明规则已经施加并换入目标程序。
    let _ = input.write_all(b"e0\n");
    let read = BufReader::new(child.stdout.take().ok_or("缺输出")?).read_line(&mut line);
    let result = if read.is_ok() && line == "e0\n" {
        guard.confirm(child.id(), ordinary)
    } else {
        let mut reason = String::new();
        let _ = child
            .stderr
            .take()
            .ok_or("缺错误输出")?
            .take(400)
            .read_to_string(&mut reason);
        Err(fault(
            &format!("sandbox-exec 未能启动：{}", reason.trim()),
            if nested() {
                "e0 正在另一层沙箱内运行，macOS 不允许嵌套。请从访达直接打开 e0 后重试"
            } else {
                "请更新 e0 或 macOS 后重试，任务和工作树已保留"
            },
        ))
    };
    drop(input);
    let _ = child.kill();
    child.wait()?;
    result
}

// 受管用例的协议回归。外层沙箱内无法再启动系统保护，先实测它确实停止执行，再直接启动模拟供应商，
// 只核对协议、记录、候选、复核与交付，不证明系统保护。
// 只编译进常规测试程序。产品和原生验收都没有这条路径。
#[cfg(all(test, not(feature = "native-acceptance")))]
pub(crate) mod protocol {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    static ACTIVE: AtomicBool = AtomicBool::new(false);
    pub(super) fn active() -> bool {
        ACTIVE.load(Ordering::SeqCst)
    }
    pub fn begin() -> Result<()> {
        ACTIVE.store(false, Ordering::SeqCst);
        // 保护可用时直接使用。只有嵌套造成的失败才转为协议回归，其他故障照常报错。
        let Err(error) = ready(&[]) else {
            return Ok(());
        };
        if !blocked(&error.to_string()) || !nested() {
            return Err(error);
        }
        eprintln!("协议回归不含系统保护 · {error}");
        ACTIVE.store(true, Ordering::SeqCst);
        Ok(())
    }
}

// 系统完整性保护的标记，由 macOS 自己设置。
#[cfg(test)]
fn restricted(path: &Path) -> bool {
    use std::os::macos::fs::MetadataExt;
    const SF_RESTRICTED: u32 = 0x0008_0000;
    path.symlink_metadata()
        .is_ok_and(|m| m.st_flags() & SF_RESTRICTED != 0)
}
// 不受限的测试进程被拒绝写入时，凭什么认定是 macOS 自己的限制，而不是查询出错。
// 带系统完整性保护标记的位置对所有进程都拒绝。/Library/Filesystems 等位置没有标记，macOS 按进程权限判断：
// 同样不受限的 launchd 放行，普通进程拒绝。两样都不符合就是对照异常。
#[cfg(test)]
fn limited(path: &str, launchd: Query) -> Result<bool> {
    Ok(restricted(Path::new(path)) || !launchd("file-write-data", path)?)
}
#[cfg(test)]
fn pinned(profile: &str, path: &str) -> bool {
    let literal = format!("(literal {})", quote(path));
    profile
        .lines()
        .any(|l| l.starts_with("(deny file-write-unlink file-mount") && l.contains(&literal))
}

// 应受保护的全部位置，含数据卷路径。常规回归据此核对规则，原生验收据此逐项查询内核。
#[cfg(test)]
fn system_places() -> Result<Vec<String>> {
    let mut out = both(SYSTEM);
    out.push("/System/Volumes/Preboot".into());
    // 系统自己登记的数据卷映射，两种写法都算系统目录。
    let links = fs::read_to_string("/usr/share/firmlinks")?;
    let links: Vec<&str> = links
        .lines()
        .filter_map(|l| l.split('\t').next())
        .filter(|p| p.starts_with("/System/"))
        .collect();
    if links.is_empty() {
        return Err("没有读到系统目录的数据卷映射".into());
    }
    for path in links.into_iter().chain(["/System", "/System/Library"]) {
        out.extend([path.to_owned(), format!("{DATA}{path}")]);
    }
    Ok(out)
}

// 按「后写优先」求某个位置最终适用的写入规则。不施加沙箱，常规回归即可发现漏写的路径。
#[cfg(test)]
fn writable(profile: &str, path: &str) -> bool {
    let mut allowed = true;
    for line in profile.lines().filter(|l| l.contains(WRITES)) {
        let hit = line.split("(subpath \"").skip(1).any(|part| {
            let base = part.split('"').next().unwrap_or_default();
            Path::new(path).starts_with(base)
        });
        if hit {
            allowed = line.starts_with("(allow");
        }
    }
    allowed
}

#[cfg(test)]
const REMOVE: &str = "file-write-unlink";
// 参数依次为操作和路径，返回是否被拒绝。
#[cfg(test)]
type Query<'a> = &'a dyn Fn(&str, &str) -> Result<bool>;
// 逐项比较受管进程和不受限的进程。系统目标必须拒绝，不看对照。普通目录只有对照也拒绝时才算平台限制，
// 其中 open 列出的目录必须能新建和写入，对照也拒绝仍算不符。移走目录本身除外：macOS 不允许普通进程移走
// 用户主目录、Library 等位置，对照同样拒绝就是平台限制，只有产品拒绝才算误拦。返回不符合要求的项目。
#[cfg(test)]
fn audit(
    system: &[&str],
    parents: &[&str],
    ordinary: &[&str],
    open: &[&str],
    product: Query,
    control: Query,
) -> Result<Vec<String>> {
    let mut wrong = vec![];
    for action in ["file-write-create", "file-write-data", REMOVE] {
        for path in system {
            if !product(action, path)? {
                wrong.push(format!("未拒绝系统目标 {action} {path}"));
            }
        }
        let others = [parents, ordinary, open].concat();
        for path in others
            .into_iter()
            .collect::<std::collections::BTreeSet<_>>()
        {
            let refused = product(action, path)?;
            if action == REMOVE && parents.contains(&path) {
                if !refused {
                    wrong.push(format!("未拒绝移走上级目录 {path}"));
                }
            } else if refused && !control(action, path)? {
                wrong.push(format!("产品新增限制 {action} {path}"));
            } else if refused && action != REMOVE && open.contains(&path) {
                wrong.push(format!("可写目录被拒绝 {action} {path}"));
            }
        }
    }
    Ok(wrong)
}

#[cfg(all(test, feature = "native-acceptance"))]
pub(crate) mod native;

#[cfg(test)]
mod tests {
    use super::*;

    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn temp(parent: &Path) -> Result<Temp> {
        let dir = parent.canonicalize()?.join(format!("e0-guard-{}", id()));
        fs::create_dir(&dir)?;
        Ok(Temp(dir))
    }

    #[link(name = "sandbox")]
    unsafe extern "C" {
        fn sandbox_compile_string(
            text: *const libc::c_char,
            params: *const libc::c_void,
            error: *mut *mut libc::c_char,
        ) -> *mut libc::c_void;
    }

    // 只编译规则，不施加沙箱。系统升级后动作名称变化会在这里先暴露。
    #[test]
    fn profile_compiles_on_this_system() -> Result<()> {
        let odd = Helpers {
            services: vec!["含\"引号\\的服务".into()],
            sockets: vec!["/private/var/run/示例.sock".into()],
        };
        for helpers in [Helpers::default(), odd, super::helpers(Path::new(DAEMONS))?] {
            let text = CString::new(profile("e0.guard.test", &helpers, &SYSTEM))?;
            let mut error = std::ptr::null_mut();
            let compiled =
                unsafe { sandbox_compile_string(text.as_ptr(), std::ptr::null(), &mut error) };
            let reason = (!error.is_null())
                .then(|| unsafe { std::ffi::CStr::from_ptr(error) }.to_string_lossy());
            assert!(!compiled.is_null(), "{reason:?}");
        }
        Ok(())
    }

    #[test]
    fn rules_cover_system_places_on_both_volumes() -> Result<()> {
        let text = profile("e0.guard.test", &Helpers::default(), &SYSTEM);
        let places = system_places()?;
        for path in &places {
            assert!(!writable(&text, path), "{path} 仍放行");
            assert!(
                !writable(&text, &format!("{path}/内部/文件")),
                "{path} 内部仍放行"
            );
        }
        for path in [
            "/Users/Shared/a",
            "/opt/a",
            "/Applications/a",
            "/usr/local/a",
            "/private/tmp/a",
            "/private/var/tmp/a",
            "/private/var/folders/a",
            "/Library/Fonts/a.ttf",
            "/Library/Frameworks/Python.framework",
            "/Library/Developer/a",
            "/Library/Audio/Presets/a",
            "/Library/Application Support/第三方软件",
        ] {
            assert!(writable(&text, path), "{path} 被误拦");
            assert!(writable(&text, &format!("{DATA}{path}")), "{path} 被误拦");
        }
        // 上级目录只禁止移走。
        for path in both(parents()) {
            assert!(pinned(&text, &path), "{path} 可被移走");
        }
        assert_eq!(
            parents().into_iter().collect::<Vec<_>>(),
            [
                "/Applications",
                "/Library",
                "/Library/Application Support",
                "/Library/Audio",
                "/Library/Audio/Plug-Ins",
                "/Library/Frameworks",
                "/private",
                "/private/var",
            ]
        );
        Ok(())
    }

    // 清单按内容归属编写，这里用本机真实目录核对：macOS 自己标为受保护的内容一项都不能漏。
    #[test]
    fn system_list_matches_this_mac() -> Result<()> {
        let text = profile("e0.guard.test", &Helpers::default(), &SYSTEM);
        let (mut marked, mut missing) = (0, vec![]);
        for dir in [
            "/Library",
            "/Library/Application Support",
            "/Library/Audio",
            "/Library/Developer",
            "/Library/Fonts",
            "/Library/Frameworks",
            "/private/var",
            "/Applications",
        ] {
            for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
                let path = entry.path();
                let name = path.to_str().ok_or("名称无法核对")?;
                if restricted(&path) {
                    marked += 1;
                    if writable(&text, name) {
                        missing.push(name.to_owned());
                    }
                }
            }
        }
        assert!(marked > 0 && missing.is_empty(), "{marked} {missing:?}");
        Ok(())
    }

    // 只有原生验收能查询真实沙箱，这里先核对判断本身：平台限制不算误拦，漏拦和误拦都不放过。
    #[test]
    fn audit_separates_platform_limits_from_product_denials() -> Result<()> {
        let run = |product: &[&str], control: &[&str]| {
            let query = |list: &[&str], action: &str, path: &str| {
                Ok(list.contains(&format!("{action} {path}").as_str()))
            };
            audit(
                &["/系统"],
                &["/上级"],
                &["/上级", "/普通"],
                &["/可写"],
                &|action, path| query(product, action, path),
                &|action, path| query(control, action, path),
            )
        };
        let limits = ["file-write-create /普通", "file-write-unlink /普通"];
        let expected = [
            "file-write-create /系统",
            "file-write-data /系统",
            "file-write-unlink /系统",
            "file-write-unlink /上级",
            limits[0],
            limits[1],
        ];
        assert!(run(&expected, &limits)?.is_empty());
        // 对照没有的拒绝属于产品误拦，普通目录、上级目录和可写目录都一样。
        for extra in [
            "file-write-data /普通",
            "file-write-create /上级",
            "file-write-create /可写",
            "file-write-data /可写",
            "file-write-unlink /可写",
        ] {
            let wrong = run(&[&expected[..], &[extra]].concat(), &limits)?;
            assert_eq!(wrong, [format!("产品新增限制 {extra}")]);
        }
        assert_eq!(run(&expected, &[])?.len(), 2);
        // 系统目标和上级目录不因对照也拒绝而放宽。
        for i in 0..4 {
            let mut product = expected.to_vec();
            let missing = product.remove(i);
            assert_eq!(run(&product, &expected)?.len(), 1, "{missing}");
        }
        // 可写目录的新建和写入不能以平台限制为由通过。两侧都不能移走目录本身，才是平台限制。
        for refused in ["file-write-create /可写", "file-write-data /可写"] {
            let both = [&expected[..], &[refused]].concat();
            assert_eq!(run(&both, &both)?, [format!("可写目录被拒绝 {refused}")]);
        }
        let both = [&expected[..], &["file-write-unlink /可写"]].concat();
        assert!(run(&both, &both)?.is_empty());
        Ok(())
    }

    // 对照被拒绝时，没有保护标记又连 launchd 也拒绝的，不能当作平台限制放过。
    #[test]
    fn platform_limit_needs_a_mark_or_a_second_process() -> Result<()> {
        let dir = temp(&env::temp_dir())?;
        let plain = dir.0.to_str().ok_or("名称无法核对")?;
        for (path, launchd, expected) in [
            ("/usr", true, true),
            (plain, false, true),
            (plain, true, false),
        ] {
            assert_eq!(limited(path, &|_, _| Ok(launchd))?, expected, "{path}");
        }
        assert!(limited(plain, &|_, _| Err("无法查询".into())).is_err());
        Ok(())
    }

    // 偏好服务的两个登记名都要断开，否则它仍可在隔离外代写。
    #[test]
    fn preference_service_is_out_of_reach() {
        let text = profile("e0.guard.test", &Helpers::default(), &SYSTEM);
        let rule = "(deny mach-lookup (global-name \"com.apple.cfprefsd.agent\") (global-name \"com.apple.cfprefsd.daemon\"))";
        assert!(text.lines().any(|line| line == rule), "{text}");
        assert!(!text.contains("(allow mach-lookup"));
    }

    // 不带沙箱的程序停止时找不到，只允许这一个例外。
    #[test]
    fn only_the_query_program_runs_outside() {
        let text = profile("e0.guard.test", &Helpers::default(), &SYSTEM);
        let rules: Vec<_> = text
            .lines()
            .filter(|l| l.contains("process-exec"))
            .collect();
        assert_eq!(rules[0], "(deny process-exec* (file-mode #o4000))");
        assert!(rules[1].starts_with("(deny process-exec* (literal "));
        assert_eq!(
            rules[2..],
            ["(allow process-exec* (literal \"/bin/ps\") (with no-sandbox))"]
        );
        assert_eq!(text.matches("no-sandbox").count(), 1);
    }

    #[test]
    fn helpers_come_from_registered_services() -> Result<()> {
        let dir = temp(&env::temp_dir())?;
        fs::write(
            dir.0.join("example.helper.plist"),
            "<?xml version=\"1.0\"?><plist version=\"1.0\"><dict><key>Label</key><string>x</string>\
             <key>MachServices</key><dict><key>example.service</key><true/></dict>\
             <key>Sockets</key><dict><key>Listener</key><dict><key>SockPathName</key>\
             <string>/var/run/example.sock</string></dict></dict></dict></plist>",
        )?;
        fs::write(dir.0.join("damaged.plist"), "不是属性列表")?;
        fs::write(dir.0.join("ignored.txt"), "")?;
        let mut found = helpers(&dir.0)?;
        found.services.sort();
        assert_eq!(
            found.services,
            ["damaged", "example.helper", "example.service"]
        );
        assert_eq!(found.sockets, ["/private/var/run/example.sock"]);
        assert!(helpers(&dir.0.join("missing"))?.services.is_empty());
        Ok(())
    }
}
