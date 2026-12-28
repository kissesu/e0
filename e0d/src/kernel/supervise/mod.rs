//! 桌面程序换版、移交与异常恢复。守护、正式后台和副本演练各自持有独立的进程职责。
mod bundle;
mod channel;
#[cfg(target_os = "macos")]
mod desktop;
mod guard;
mod probe;
mod service;
mod upgrade;

use anyhow::{Context, Result, bail};
pub use bundle::manifest;
pub(crate) use bundle::packaged;
pub(crate) fn can_exchange(app: &Path) -> Result<()> {
    #[cfg(target_os = "macos")]
    desktop::exited(app)?;
    #[cfg(not(target_os = "macos"))]
    let _ = app;
    Ok(())
}
pub(crate) fn inspect_candidate(app: &std::path::Path) -> anyhow::Result<serde_json::Value> {
    bundle::inspect(app)
}
#[cfg(target_os = "macos")]
pub(crate) use desktop::is_desktop;
use std::path::Path;

pub fn execute(command: &str, root: &Path, args: &[String]) -> Result<()> {
    let value = |name: &str| {
        args.windows(2)
            .find(|v| v[0] == name)
            .map(|v| v[1].as_str())
    };
    let plan = value("--plan").map(Path::new);
    let handoff = value("--handoff").unwrap_or_default().to_owned();
    let report = match command {
        "serve" => {
            return service::serve(
                root,
                plan.map(Path::to_owned),
                value("--guard").unwrap_or_default().into(),
                handoff,
            );
        }
        "guard" => return guard::run(root, plan, handoff),
        "probe" => return probe::serve(root, value("--probe-id").context("缺少副本登记号")?),
        "upgrade" => upgrade::install(
            root,
            Path::new(value("--app").context("缺少目标应用包")?),
            Path::new(value("--candidate").context("缺少候选应用包")?),
        )?,
        "recover-upgrade" => upgrade::recover(root)?,
        _ => bail!("未知升级操作"),
    };
    println!("{}", serde_json::to_string(&report)?);
    Ok(())
}
