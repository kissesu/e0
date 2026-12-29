//! 只登记一个独占的 HTTPS 端口。撤销前重新读取 Serve 的实际目标，绝不 reset。
use super::*;
use std::{
    io::Read,
    path::PathBuf,
    process::{Command, Stdio},
    time::Instant,
};

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Site {
    pub host: String,
    pub port: u16,
    pub local: u16,
}
impl Site {
    pub fn origin(&self) -> String {
        if self.port == 443 {
            format!("https://{}", self.host)
        } else {
            format!("https://{}:{}", self.host, self.port)
        }
    }
    pub fn addr(&self) -> String {
        format!("{}:{}", self.host, self.port)
    }
    fn proxy(&self) -> String {
        format!("http://127.0.0.1:{}", self.local)
    }
    fn owns(&self, config: &Value) -> bool {
        let handlers = &config["Web"][self.addr()]["Handlers"];
        handlers.as_object().is_some_and(|h| h.len() == 1)
            && handlers["/"]["Proxy"] == self.proxy()
            && config["TCP"][self.port.to_string()]["HTTPS"] == true
    }
    pub fn from_row(row: &Value) -> Self {
        Self {
            host: field(row, "host").to_owned(),
            port: row["port"].as_u64().unwrap() as u16,
            local: row["local_port"].as_u64().unwrap() as u16,
        }
    }
}

pub(super) struct Funnel {
    pub cli: PathBuf,
    pub host: String,
    pub ports: Vec<u16>,
    legacy: bool,
}

pub(super) fn find() -> Result<PathBuf> {
    // 调试验收副本只能用同目录下的命令替身，缺失时也不能操作本机的 Tailscale。
    #[cfg(debug_assertions)]
    if std::env::var_os("E0_CODEX_BIN").is_some() {
        return Ok(std::env::current_exe()?.with_file_name("tailscale"));
    }
    [
        "/Applications/Tailscale.app/Contents/MacOS/Tailscale",
        "/opt/homebrew/bin/tailscale",
        "/usr/local/bin/tailscale",
    ]
    .into_iter()
    .map(PathBuf::from)
    .find(|p| p.is_file())
    .context("未安装 Tailscale。请在 Mac 上安装并登录官网独立版或 App Store 版。")
}

// 首次授权可能等待浏览器操作。限定等待时间，不把网络状态和登录资料写进日志。
fn run(cli: &Path, args: &[&str]) -> Result<String> {
    let mut child = Command::new(cli)
        .args(args)
        .env("TAILSCALE_BE_CLI", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context("无法启动 Tailscale，请检查安装")?;
    let mut out = child.stdout.take().unwrap();
    let reader = thread::spawn(move || {
        let mut text = String::new();
        out.read_to_string(&mut text).map(|_| text)
    });
    let start = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait()? {
            break s;
        }
        if start.elapsed() > Duration::from_secs(8) {
            let _ = child.kill();
            child.wait()?;
            bail!("Tailscale 未响应。请先在 Tailscale 后台允许这台 Mac 使用 Funnel");
        }
        thread::sleep(Duration::from_millis(20));
    };
    let data = reader
        .join()
        .map_err(|_| anyhow::anyhow!("读取 Tailscale 状态失败"))??;
    ensure!(
        status.success(),
        "Tailscale {} 未成功，请检查登录、HTTPS 证书和 Funnel 权限",
        args[0]
    );
    Ok(data)
}
fn occupied(v: &Value, port: u16) -> bool {
    let key = port.to_string();
    v["TCP"].get(&key).is_some()
        || ["Web", "AllowFunnel"].iter().any(|k| {
            v[*k]
                .as_object()
                .is_some_and(|m| m.keys().any(|s| s.ends_with(&format!(":{port}"))))
        })
        || v["Foreground"]
            .as_object()
            .is_some_and(|m| m.values().any(|cfg| occupied(cfg, port)))
}
fn allowed(cap: &str, port: u16) -> bool {
    cap.strip_prefix("https://tailscale.com/cap/funnel-ports?ports=")
        .is_some_and(|list| {
            list.replace("%2C",",").replace("%2c",",").split(',').any(|range| {
            let (from,to)=range.split_once('-').unwrap_or((range,range));
            matches!((from.parse::<u16>(),to.parse::<u16>()),(Ok(a),Ok(b)) if a<=port && port<=b)
        })
        })
}

impl Funnel {
    pub fn inspect(cli: PathBuf) -> Result<Self> {
        let raw = run(&cli, &["version"])?;
        let version = raw
            .lines()
            .next()
            .unwrap_or("")
            .split('-')
            .next()
            .unwrap_or("")
            .split('.')
            .map(str::parse::<u32>)
            .collect::<Result<Vec<_>, _>>()
            .context("无法识别 Tailscale 版本")?;
        ensure!(
            version.as_slice() >= &[1, 38, 3][..],
            "请把 Tailscale 升级到 1.38.3 或更高版本"
        );
        let legacy = version.as_slice() < &[1, 52][..];
        let status: Value = serde_json::from_str(&run(&cli, &["status", "--json"])?)?;
        ensure!(
            status["BackendState"] == "Running",
            "请在这台 Mac 上打开 Tailscale 并登录"
        );
        let host = field(&status["Self"], "DNSName")
            .trim_end_matches('.')
            .to_ascii_lowercase();
        ensure!(
            status["CurrentTailnet"]["MagicDNSEnabled"] != false
                && host.ends_with(".ts.net")
                && host
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-')),
            "请在 Tailscale 后台的 DNS 中开启 MagicDNS"
        );
        ensure!(
            status["CertDomains"]
                .as_array()
                .is_some_and(|list| list.iter().any(|d| d == &host)),
            "请在 Tailscale 后台的 DNS 中启用 HTTPS 证书"
        );
        let node = &status["Self"];
        let caps: Vec<&str> = node["CapMap"]
            .as_object()
            .into_iter()
            .flat_map(|m| m.keys().map(String::as_str))
            .chain(
                node["Capabilities"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str),
            )
            .collect();
        let ports: Vec<u16> = [8443, 443, 10000]
            .into_iter()
            .filter(|p| caps.iter().any(|cap| allowed(cap, *p)))
            .collect();
        ensure!(
            !caps.contains(&"https://tailscale.com/cap/warn-funnel-no-https"),
            "请在 Tailscale 后台的 DNS 中启用 HTTPS 证书"
        );
        ensure!(
            !caps.contains(&"https://tailscale.com/cap/warn-funnel-no-invite")
                && caps.contains(&"funnel")
                && !ports.is_empty(),
            "请在 Tailscale 后台的访问控制中为此 Mac 允许 Funnel，并开放 8443、443 或 10000 之一"
        );
        Ok(Self {
            cli,
            host,
            ports,
            legacy,
        })
    }
    fn config(&self) -> Result<Value> {
        let config: Value = serde_json::from_str(&run(&self.cli, &["serve", "status", "--json"])?)?;
        // 老版未配置过 Serve 时，命令行按空指针输出 JSON null。
        ensure!(
            config.is_object() || config.is_null(),
            "无法核对 Tailscale 现有发布"
        );
        Ok(config)
    }
    pub fn choose(&self, local: u16) -> Result<Site> {
        let status = self.config()?;
        let port = *self
            .ports
            .iter()
            .find(|p| !occupied(&status, **p))
            .context("Funnel 允许的端口均已占用，请先腾出一个端口")?;
        Ok(Site {
            host: self.host.clone(),
            port,
            local,
        })
    }
    pub fn publish(&self, site: &Site, existing: bool) -> Result<()> {
        ensure!(self.host == site.host, "Mac 地址已变化，请重新配对");
        let status = self.config()?;
        if existing && site.owns(&status) && status["AllowFunnel"][site.addr()] == true {
            return Ok(());
        }
        ensure!(
            self.ports.contains(&site.port) && !occupied(&status, site.port),
            "Funnel 端口已被占用，未改动其他发布"
        );
        if self.legacy {
            run(
                &self.cli,
                &["serve", &format!("https:{}", site.port), "/", &site.proxy()],
            )?;
            if let Err(e) = run(&self.cli, &["funnel", &site.port.to_string(), "on"]) {
                self.remove(site)?;
                return Err(e);
            }
        } else {
            run(
                &self.cli,
                &[
                    "funnel",
                    "--bg",
                    &format!("--https={}", site.port),
                    &site.proxy(),
                ],
            )?;
        }
        let status = self.config()?;
        ensure!(
            site.owns(&status) && status["AllowFunnel"][site.addr()] == true,
            "Funnel 未发布到 e0 的手机入口"
        );
        Ok(())
    }
    pub fn remove(&self, site: &Site) -> Result<()> {
        let status = self.config()?;
        if !site.owns(&status) {
            return Ok(());
        }
        if self.legacy {
            if status["AllowFunnel"][site.addr()] == true {
                run(&self.cli, &["funnel", &site.port.to_string(), "off"])?;
            }
            run(
                &self.cli,
                &["serve", &format!("https:{}", site.port), "/", "off"],
            )?;
        } else {
            run(
                &self.cli,
                &["funnel", &format!("--https={}", site.port), "off"],
            )?;
        }
        Ok(())
    }
}
