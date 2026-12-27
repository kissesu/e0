use anyhow::{Context, Result, bail, ensure};
use e0d::{
    api,
    db::{Store, redact},
    ipc::{self, Owner, Server},
    runtime::Runtime,
};
use serde_json::{Value, json};
use std::{env, io::Read, path::PathBuf, sync::Arc, thread};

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
    let plan = param("--plan");
    let cmd = args.first().map(String::as_str).unwrap_or("serve");
    match cmd {
        "import" => {
            let source = param("--source").context("缺少原型数据目录")?;
            let owner = Owner::acquire(&root)?;
            let store = Store::create(&owner.root)?;
            store.write(|db| e0d::ensemble::init(db, &store.root))?;
            let report = e0d::migration::import(&store, &source, &plan.context("缺少原方案路径")?)?;
            println!("{}", serde_json::to_string(&report)?);
            Ok(())
        }
        "serve" => {
            let owner = Owner::acquire(&root)?;
            let store = Store::create(&owner.root)?;
            let plan=match plan {
                Some(path)=>path,
                None=>store.read(|db|{
                    let path:String=db.query_row("SELECT coalesce(json_extract(nullif(imported,''),'$.plan'),'') FROM settings",[],|row|row.get(0))?;
                    Ok(PathBuf::from(path))
                })?,
            };
            let rt = Runtime::new(store, plan)?;
            let server = Server::bind(owner, &rt.store)?;
            let scheduler = rt.clone();
            let worker = thread::spawn(move || scheduler.drive());
            let dispatch = rt.clone();
            let result = server.serve(
                rt.stopping.clone(),
                Arc::new(move |method, p| api::handle(&dispatch, method, p)),
            );
            rt.shutdown();
            worker
                .join()
                .map_err(|_| anyhow::anyhow!("调度服务异常结束"))?;
            result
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
