//! 模型域名逐个核对。匿名检查和官方客户端是宿主同一沙箱里的直接子进程。
//! 不在任务事务内联网，切换网络后，旧回合仍须核对它启动时拿到的那组代理变量。
use crate::{db::event, runtime::Runtime};
use anyhow::{Result, ensure};
use rusqlite::Connection;
use serde_json::json;
use std::{
    env,
    process::{Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

// 随版本核对两家公布的国家和地区，来源见架构文档。只接受准确的两位代码。
const OPENAI: &str = "AD AE AF AG AL AM AO AR AT AU AW AX AZ BA BB BD BE BF BG BH BI BJ BL BM BN BO BR BS BT BW BZ CA CD CF CG CH CI CL CM CO CR CV CY CZ DE DJ DK DM DO DZ EC EE EG ER ES ET FI FJ FM FO FR GA GB GD GE GF GH GL GM GN GP GQ GR GT GW GY HN HR HT HU ID IE IL IN IQ IS IT JM JO JP KE KG KH KI KM KN KR KW KY KZ LA LB LC LI LK LR LS LT LU LV LY MA MC MD ME MF MG MH MK ML MM MN MQ MR MT MU MV MW MX MY MZ NA NC NE NG NI NL NO NP NR NZ OM PA PE PF PG PH PK PL PM PS PT PW PY QA RE RO RS RW SA SB SC SD SE SG SH SI SJ SK SL SM SN SO SR SS ST SV SZ TD TF TG TH TJ TL TM TN TO TR TT TV TW TZ UA UG US UY UZ VA VC VN VU WF WS YE YT ZA ZM ZW";
const ANTHROPIC: &str = "AD AE AG AL AM AO AR AT AU AZ BA BB BD BE BF BG BH BI BJ BN BO BR BS BT BW BZ CA CD CF CG CH CI CL CM CO CR CV CY CZ DE DJ DK DM DO DZ EC EE EG ER ES ET FI FJ FM FR GA GB GD GE GH GM GN GQ GR GT GW GY HN HR HT HU ID IE IL IN IQ IS IT JM JO JP KE KG KH KI KM KN KR KW KZ LA LB LC LI LK LR LS LT LU LV LY MA MC MD ME MG MH MK ML MN MR MT MU MV MW MX MY MZ NA NE NG NI NL NO NP NR NZ OM PA PE PG PH PK PL PS PT PW PY QA RO RS RW SA SB SC SD SE SG SI SK SL SM SN SO SR SS ST SV SZ TD TG TH TJ TL TM TN TO TR TT TV TW TZ UA UG US UY UZ VA VC VN VU WS ZA ZM ZW";
static CODEX: Gate = Gate::new("chatgpt.com", OPENAI);
static CLAUDE: Gate = Gate::new("api.anthropic.com", ANTHROPIC);
static NETWORK: AtomicU64 = AtomicU64::new(1);
const PAUSED: &str = "成员已暂停调用模型，出口恢复后自动继续。";

fn gate(provider: &str) -> &'static Gate {
    match provider {
        "codex" => &CODEX,
        "claude" => &CLAUDE,
        _ => unreachable!("未知的模型客户端"),
    }
}

#[derive(PartialEq, Eq)]
struct Proxy {
    address: String,
    exceptions: String,
}

impl Proxy {
    fn read(url: &str) -> Option<Self> {
        #[cfg(debug_assertions)]
        if offline() {
            let address = env::var_os("E0_FIXTURE_TRACE")
                .and_then(|dir| {
                    std::fs::read_to_string(std::path::PathBuf::from(dir).join("proxy")).ok()
                })
                .unwrap_or_default();
            return Self::resolve(None, String::new(), || Some(address));
        }
        let variable = |name: &str| {
            env::var(name.to_ascii_lowercase())
                .or_else(|_| env::var(name))
                .ok()
                .filter(|s| !s.is_empty())
        };
        let explicit = ["HTTPS_PROXY", "ALL_PROXY", "HTTP_PROXY"]
            .into_iter()
            .find_map(variable);
        let exceptions = variable("NO_PROXY").unwrap_or_default();
        Self::resolve(explicit, exceptions, || system_proxy(url))
    }

    fn resolve(
        explicit: Option<String>,
        exceptions: String,
        system: impl FnOnce() -> Option<String>,
    ) -> Option<Self> {
        let (address, exceptions) = match explicit {
            Some(s) => (s, exceptions),
            None => (system()?, String::new()),
        };
        // 匿名检查不接收用户名、密码、令牌、配置文件或代理认证。
        if !address.is_empty() {
            let uri: axum::http::Uri = address.parse().ok()?;
            if !matches!(uri.scheme_str(), Some("http" | "https"))
                || uri.host()?.is_empty()
                || address.contains('@')
                || uri.query().is_some()
                || uri.path() != "/"
            {
                return None;
            }
        }
        Some(Self {
            address,
            exceptions,
        })
    }

    fn apply(&self, command: &mut Command) {
        for name in ["HTTPS_PROXY", "HTTP_PROXY", "ALL_PROXY", "NO_PROXY"] {
            let value = if name == "NO_PROXY" {
                &self.exceptions
            } else {
                &self.address
            };
            for key in [name.to_owned(), name.to_ascii_lowercase()] {
                if value.is_empty() {
                    command.env_remove(key);
                } else {
                    command.env(key, value);
                }
            }
        }
    }
}

#[cfg(target_os = "macos")]
fn system_proxy(url: &str) -> Option<String> {
    use std::ffi::{CStr, CString, c_char};
    unsafe extern "C" {
        fn e0_proxy(url: *const c_char, out: *mut c_char, len: usize) -> i32;
    }
    let url = CString::new(url).ok()?;
    let mut buf = [0i8; 560];
    // 目标地址由上方域名常量构造，返回值 0 为直连，负数为无法统一代理。
    match unsafe { e0_proxy(url.as_ptr(), buf.as_mut_ptr(), buf.len()) } {
        0 => Some(String::new()),
        1 => Some(
            unsafe { CStr::from_ptr(buf.as_ptr()) }
                .to_str()
                .ok()?
                .to_owned(),
        ),
        _ => None,
    }
}
#[cfg(not(target_os = "macos"))]
fn system_proxy(_: &str) -> Option<String> {
    Some(String::new())
}

fn anonymous(url: &str, proxy: &Proxy) -> Command {
    let mut c = Command::new("/usr/bin/curl");
    c.env_clear()
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .args([
            "-q",
            "--silent",
            "--fail",
            "--proto",
            "=https",
            "--max-time",
            "5",
            "--max-filesize",
            "4096",
            "--write-out",
            "\n%{http_code}",
            url,
        ]);
    proxy.apply(&mut c);
    c
}

fn location(host: &str, text: &str) -> Option<String> {
    let mut fields = text.lines().filter_map(|s| s.split_once('='));
    let mut loc = None;
    for (key, value) in &mut fields {
        match key {
            "h" if value != host => return None,
            "loc"
                if loc.is_none()
                    && value.len() == 2
                    && value.bytes().all(|b| b.is_ascii_uppercase()) =>
            {
                loc = Some(value.to_owned())
            }
            "loc" => return None,
            _ => {}
        }
    }
    loc
}

#[cfg(debug_assertions)]
fn offline() -> bool {
    cfg!(any(test, e0_replay_tests))
        || env::var_os("E0_CODEX_BIN").is_some()
        || env::var_os("E0_CLAUDE_BRIDGE").is_some()
}

fn trace(host: &str, proxy: &Proxy) -> Option<String> {
    #[cfg(debug_assertions)]
    if offline() {
        return match env::var_os("E0_FIXTURE_TRACE") {
            Some(dir) => location(
                host,
                &std::fs::read_to_string(std::path::PathBuf::from(dir).join(host)).ok()?,
            ),
            None => Some("US".into()),
        };
    }
    let result = anonymous(&format!("https://{host}/cdn-cgi/trace"), proxy)
        .output()
        .ok()?;
    if !result.status.success() || result.stdout.len() > 4100 {
        return None;
    }
    location(
        host,
        std::str::from_utf8(&result.stdout)
            .ok()?
            .strip_suffix("\n200")?,
    )
}

#[derive(Clone, PartialEq, Eq, Debug)]
enum Status {
    Ready,
    Blocked(Option<String>),
}
impl Status {
    fn warning(&self) -> String {
        match self {
            Self::Ready => String::new(),
            Self::Blocked(Some(code)) => {
                format!("模型请求的出口在 {code}，不在服务商支持的地区。{PAUSED}")
            }
            Self::Blocked(None) => format!("暂时无法核对模型请求的出口。{PAUSED}"),
        }
    }
}

struct Sample {
    epoch: u64,
    at: Instant,
    status: Status,
}
pub(crate) struct Route {
    proxy: Option<Proxy>,
    sample: Mutex<Option<Sample>>,
}
impl Route {
    fn due(&self) -> bool {
        #[cfg(debug_assertions)]
        if offline() && env::var_os("E0_FIXTURE_TRACE").is_some() {
            return true;
        }
        self.sample.lock().unwrap().as_ref().is_none_or(|s| {
            s.epoch != NETWORK.load(Ordering::Acquire)
                || s.at.elapsed()
                    >= Duration::from_secs(if s.status == Status::Ready { 45 } else { 6 })
        })
    }
    fn current(&self) -> Option<Status> {
        let guard = self.sample.lock().unwrap();
        let s = guard.as_ref()?;
        let ttl = Duration::from_secs(55);
        (s.epoch == NETWORK.load(Ordering::Acquire) && s.at.elapsed() < ttl)
            .then(|| s.status.clone())
    }
    pub(crate) fn allowed(&self) -> bool {
        self.current() == Some(Status::Ready)
    }
}

struct Gate {
    host: &'static str,
    supported: &'static str,
    refresh: Mutex<()>,
    routes: Mutex<Vec<Arc<Route>>>,
}
impl Gate {
    const fn new(host: &'static str, supported: &'static str) -> Self {
        Self {
            host,
            supported,
            refresh: Mutex::new(()),
            routes: Mutex::new(Vec::new()),
        }
    }
    fn classify(&self, loc: Option<String>) -> Status {
        if loc.as_ref().is_some_and(|s| {
            self.supported
                .split_ascii_whitespace()
                .any(|code| code == s)
        }) {
            Status::Ready
        } else {
            Status::Blocked(loc)
        }
    }
    fn current(&self) -> Option<Arc<Route>> {
        self.routes.lock().unwrap().first().cloned()
    }

    fn update(&self) {
        let _guard = self.refresh.lock().unwrap();
        let epoch = NETWORK.load(Ordering::Acquire);
        let routes = {
            let mut routes = self.routes.lock().unwrap();
            if routes.first().is_none_or(|r| r.due()) {
                let proxy = Proxy::read(&format!("https://{}/cdn-cgi/trace", self.host));
                if let Some(i) = routes.iter().position(|r| r.proxy == proxy) {
                    routes.swap(0, i)
                } else {
                    routes.insert(
                        0,
                        Arc::new(Route {
                            proxy,
                            sample: Mutex::new(None),
                        }),
                    )
                }
            }
            // 第一条用于新回合，其他条只跟随仍在运行的客户端。
            let mut first = true;
            routes.retain(|r| std::mem::take(&mut first) || Arc::strong_count(r) > 1);
            routes.clone()
        };
        for route in routes {
            if !route.due() {
                continue;
            }
            let at = Instant::now();
            let status = self.classify(route.proxy.as_ref().and_then(|p| trace(self.host, p)));
            *route.sample.lock().unwrap() = Some(Sample { epoch, at, status });
        }
    }

    fn warning(&self) -> Option<Status> {
        let routes = self.routes.lock().unwrap();
        if routes.is_empty() {
            return None;
        }
        let mut warning = Status::Ready;
        for r in routes.iter() {
            let s = r.current()?;
            if s != Status::Ready {
                warning = s
            }
        }
        Some(warning)
    }
}

pub(crate) fn paused(provider: &str) -> Option<String> {
    match gate(provider).current()?.current()? {
        Status::Ready => None,
        status => Some(status.warning()),
    }
}

pub(crate) fn accepting(provider: &str) -> bool {
    gate(provider).current().is_some_and(|r| r.allowed())
}

pub(crate) fn check(provider: &str) -> Result<Arc<Route>> {
    let g = gate(provider);
    if !accepting(provider) {
        g.update()
    }
    let r = g.current().unwrap();
    let result = r.current().unwrap_or(Status::Blocked(None));
    ensure!(result == Status::Ready, "{}", result.warning());
    Ok(r)
}
pub(crate) fn configure(
    command: &mut Command,
    provider: &str,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> Result<Arc<Route>> {
    // 领取与启动之间若发生了网络切换，保留当前尝试，在回合内等待而不重新领取。
    loop {
        match check(provider) {
            Ok(r) => {
                r.proxy.as_ref().unwrap().apply(command);
                return Ok(r);
            }
            Err(_) if cancel.is_some_and(|c| !c.load(Ordering::Acquire)) => {
                thread::sleep(Duration::from_millis(200))
            }
            Err(e) => return Err(e),
        }
    }
}

pub(crate) fn warning(db: &Connection) -> Result<String> {
    Ok(db.query_row("SELECT warning FROM model_egress", [], |r| r.get(0))?)
}

pub(super) fn publish(rt: &Runtime, warning: &str) -> Result<()> {
    let changed=rt.store.write(|db|{
        let old=self::warning(db)?;
        if old==warning{return Ok(false)}
        // 出口在暂停期间再次变化只更新提示条。恢复之后再发生的中断才能重新通知。
        db.execute("UPDATE model_egress SET warning=?1,
            desktop=CASE WHEN ?1='' THEN 0 WHEN warning='' THEN 1 ELSE desktop END,
            phone=CASE WHEN ?1='' THEN 0 WHEN warning='' AND EXISTS(SELECT 1 FROM phone_push) THEN 1 ELSE phone END",
            [warning])?;
        event(db,"model.egress","","host",json!({"warning":warning}))?;
        Ok(true)
    })?;
    if changed {
        rt.notify()
    }
    Ok(())
}

pub(crate) fn watch(rt: &Arc<Runtime>) {
    #[cfg(target_os = "macos")]
    {
        #[cfg(debug_assertions)]
        let observe = !offline();
        #[cfg(not(debug_assertions))]
        let observe = true;
        if observe {
            let stopping = Arc::clone(&rt.stopping);
            thread::spawn(move || {
                use std::ffi::c_void;
                unsafe extern "C" {
                    fn e0_system_watch(
                        network: i32,
                        state: *const c_void,
                        event: extern "C" fn(*const c_void, i32) -> i32,
                    ) -> i32;
                }
                extern "C" fn change(ptr: *const c_void, event: i32) -> i32 {
                    if event != 0 {
                        NETWORK.fetch_add(1, Ordering::AcqRel);
                    }
                    // 上下文由监听线程持有，系统通知注销前不会释放。
                    let stop = unsafe { &*ptr.cast::<std::sync::atomic::AtomicBool>() };
                    i32::from(!stop.load(Ordering::Acquire))
                }
                if unsafe { e0_system_watch(1, Arc::as_ptr(&stopping).cast(), change) } != 0 {
                    eprintln!("无法订阅网络变化，模型请求出口仍按周期核对，检查结果最多有效 55 秒");
                }
            });
        }
    }
    for g in [&CODEX, &CLAUDE] {
        let stop = Arc::clone(&rt.stopping);
        thread::spawn(move || {
            while !stop.load(Ordering::Acquire) {
                g.update();
                thread::sleep(Duration::from_millis(250));
            }
        });
    }
    let weak = Arc::downgrade(rt);
    thread::spawn(move || {
        let mut previous = None;
        while let Some(rt) = weak.upgrade() {
            if rt.stopping.load(Ordering::Acquire) {
                break;
            }
            if let (Some(a), Some(b)) = (CODEX.warning(), CLAUDE.warning()) {
                let next = (a, b);
                if previous.as_ref() != Some(&next) {
                    let warning = match &next {
                        (a, b) if a == b => a.warning(),
                        (a, Status::Ready) => format!("Codex · {}", a.warning()),
                        (Status::Ready, b) => format!("Claude · {}", b.warning()),
                        (a, b) => format!(
                            "Codex · {}Claude · {}",
                            a.warning().trim_end_matches(PAUSED),
                            b.warning()
                        ),
                    };
                    match publish(&rt, &warning) {
                        Ok(()) => {
                            if previous.as_ref().is_some_and(|(a, b)| {
                                *a != Status::Ready && next.0 == Status::Ready
                                    || *b != Status::Ready && next.1 == Status::Ready
                            }) {
                                rt.warm_models();
                                rt.notify();
                            }
                            previous = Some(next);
                        }
                        Err(e) => eprintln!("无法更新模型请求出口提示。{e}"),
                    }
                }
            }
            drop(rt);
            thread::sleep(Duration::from_millis(250));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_supported_country_and_an_exact_domain_are_accepted() {
        for g in [&CODEX, &CLAUDE] {
            for (code, ready) in [
                ("CN", false),
                ("HK", false),
                ("MO", false),
                ("US", true),
                ("ZZ", false),
            ] {
                let data = format!("h={}\nip=192.0.2.1\nloc={code}\n", g.host);
                assert_eq!(g.classify(location(g.host, &data)) == Status::Ready, ready)
            }
            for malformed in [
                "",
                "loc=us",
                "loc= USA",
                "loc=US\nloc=CN",
                "h=other.invalid\nloc=US",
                "badloc=US",
            ] {
                assert_eq!(
                    g.classify(location(g.host, malformed)),
                    Status::Blocked(None)
                )
            }
        }
        assert!(matches!(CODEX.classify(None), Status::Blocked(None)));
    }

    #[test]
    fn proxy_only_is_shared_without_any_account_or_cookie() {
        let address = "http://127.0.0.1:9080";
        let proxy = Proxy::resolve(None, String::new(), || Some(address.to_owned())).unwrap();
        let mut member = Command::new("替身");
        proxy.apply(&mut member);
        for g in [&CODEX, &CLAUDE] {
            let url = format!("https://{}/cdn-cgi/trace", g.host);
            let probe = anonymous(&url, &proxy);
            let args = probe
                .get_args()
                .map(|a| a.to_str().unwrap())
                .collect::<Vec<_>>();
            assert_eq!(
                args,
                [
                    "-q",
                    "--silent",
                    "--fail",
                    "--proto",
                    "=https",
                    "--max-time",
                    "5",
                    "--max-filesize",
                    "4096",
                    "--write-out",
                    "\n%{http_code}",
                    &url
                ]
            );
            let vars = probe.get_envs().collect::<Vec<_>>();
            assert_eq!(
                vars,
                member
                    .get_envs()
                    .filter(|(_, v)| v.is_some())
                    .collect::<Vec<_>>()
            );
            assert!(vars.iter().all(
                |(k, v)| k.to_string_lossy().to_lowercase().ends_with("_proxy")
                    && v.unwrap() == address
            ));
            assert_eq!(vars.len(), 6);
        }
        assert!(
            Proxy::resolve(
                Some("http://user:pw@localhost".into()),
                String::new(),
                || unreachable!()
            )
            .is_none()
        );
        assert!(Proxy::resolve(None, String::new(), || None).is_none());
        assert!(Proxy::resolve(Some(address.into()), String::new(), || unreachable!()).is_some());
    }

    #[test]
    fn stale_or_pre_switch_sample_never_allows_work() {
        for (epoch, age) in [(0, 0), (NETWORK.load(Ordering::Acquire), 60)] {
            let route = Route {
                proxy: None,
                sample: Mutex::new(Some(Sample {
                    epoch,
                    at: Instant::now() - Duration::from_secs(age),
                    status: Status::Ready,
                })),
            };
            assert!(route.due());
            assert!(!route.allowed());
        }
    }
}
