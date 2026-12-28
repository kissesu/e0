use anyhow::{Context, Result, bail, ensure};
use e0d::{db::redact, ipc, supervise};
use serde_json::{Value, json};
use std::{env, io::Read, path::PathBuf};

fn execute() -> Result<()> {
    unsafe {
        libc::umask(0o077);
    }
    let args = env::args().skip(1).collect::<Vec<_>>();
    let param = |name: &str| {
        args.iter()
            .position(|v| v == name)
            .and_then(|i| args.get(i + 1))
            .map(PathBuf::from)
    };
    let root = param("--data")
        .or_else(|| {
            env::var_os("HOME")
                .map(|h| PathBuf::from(h).join("Library/Application Support/e0-next"))
        })
        .context("找不到用户目录")?;
    ensure!(root.is_absolute(), "数据目录必须是绝对路径");
    let cmd = args.first().map(String::as_str).unwrap_or("serve");
    match cmd {
        "login" => {
            ensure!(args.len() == 2, "请指定一个本机客户端");
            e0d::native::login(&args[1])
        }
        "study" => {
            ensure!(param("--data").is_some(), "请显式指定本次研究的数据目录");
            let mode = args.get(1).context("缺少研究操作")?;
            let input = serde_json::from_reader(std::io::stdin().lock())?;
            let result = e0d::study::execute(mode, &root, &input)?;
            println!("{}", serde_json::to_string(&result)?);
            Ok(())
        }
        "serve" | "guard" | "upgrade" | "recover-upgrade" | "probe" => {
            supervise::execute(cmd, &root, &args)
        }
        "status" | "shutdown" | "rpc" => {
            let (method, input) = if cmd == "rpc" {
                let name = args.get(1).context("缺少操作名")?;
                let mut data = String::new();
                std::io::stdin().read_to_string(&mut data)?;
                let body = if data.trim().is_empty() {
                    json!({})
                } else {
                    serde_json::from_str::<Value>(&data)?
                };
                (name.as_str(), body)
            } else {
                (cmd, json!({}))
            };
            let result = ipc::request(&root, method, &input)?;
            println!("{}", serde_json::to_string(&result)?);
            Ok(())
        }
        "replay" => {
            let report = e0d::replay_sample(args.get(1).context("缺少复现类型")?)?;
            println!("{}", serde_json::to_string(&report)?);
            Ok(())
        }
        "build" => {
            println!("{}", e0d::db::build());
            Ok(())
        }
        _ => bail!("未知命令"),
    }
}
fn main() {
    if let Err(e) = execute() {
        eprintln!("{}", redact(&format!("{e:#}")));
        std::process::exit(1)
    }
}
