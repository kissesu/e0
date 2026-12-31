//! 只编排本回合已登记的协作工具。子进程不接收成员身份、工作目录或后台地址。
use crate::db::{field, redact, sha};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    path::PathBuf,
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

const NAME: &str = "e0_code";
const MAX: u64 = 8 * 1024 * 1024;
fn program() -> Option<(PathBuf, PathBuf)> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    #[cfg(debug_assertions)]
    let (bin, dir) = {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../desktop");
        (
            root.join("node_modules/electron/dist/Electron.app/Contents/MacOS/Electron"),
            root.join("dist/code"),
        )
    };
    #[cfg(not(debug_assertions))]
    let (bin, dir) = {
        let exe = std::env::current_exe().ok()?;
        let root = exe.parent()?;
        (root.join("../MacOS/e0"), root.join("runtime"))
    };
    let entry = dir.join("codemode.cjs");
    (bin.is_file() && entry.is_file() && dir.join("seatbelt.node").is_file())
        .then_some((bin, entry))
}

// 启动或通信故障后本进程不再登记编排入口。原工具始终可由原生客户端独立直调。
static UNAVAILABLE: AtomicBool = AtomicBool::new(false);
pub fn prepare(tools: &mut Vec<Value>) {
    if tools.len() < 3
        || tools.iter().any(|t| t["name"] == NAME)
        || UNAVAILABLE.load(Ordering::Acquire)
        || program().is_none()
    {
        return;
    }
    for t in tools.iter_mut() {
        if !matches!(
            field(t, "name"),
            "e0_record_read"
                | "e0_record_search"
                | "e0_member_message"
                | "e0_human_request"
                | "e0_read"
                | "e0_command"
                | "e0_check"
        ) {
            t["deferLoading"] = json!(true);
        }
    }
    tools.push(json!({"name":NAME,"description":"批量读取、循环或大结果统计优先用 code，JS 例 async()=>{const r=await codemode.e0_record_search({query:'x'});return (r.records??r).length}。仅限当前 e0 工具。query 搜索，传完整名称取类型。小结果、单页历史或日志、写操作直接调原工具。按 before 翻页，缺失即停止。","inputSchema":{"type":"object","additionalProperties":false,"properties":{"code":{"type":"string"},"query":{"type":"string"}}}}));
}

// 所有写入均在管道线程，故即便对端停止读写也能超时、取消并回收。
fn exchange(
    mut input: impl Write,
    output: impl Read,
    rx: mpsc::Receiver<Value>,
    tx: mpsc::SyncSender<Value>,
) -> Result<()> {
    let mut out = BufReader::new(output);
    let mut hello = String::new();
    out.by_ref().take(128).read_line(&mut hello)?;
    let ready: Value = serde_json::from_str(&hello)?;
    ensure!(ready["ready"] == true, "隔离器未就绪");
    tx.send(ready)?;
    while let Ok(value) = rx.recv() {
        let line = serde_json::to_vec(&value)?;
        ensure!(line.len() < MAX as usize, "数据过大");
        input.write_all(&line)?;
        input.write_all(b"\n")?;
        input.flush()?;
        let mut buf = Vec::new();
        let size = out.by_ref().take(MAX).read_until(b'\n', &mut buf)?;
        ensure!(size > 0 && buf.last() == Some(&b'\n'), "管道中断");
        tx.send(serde_json::from_slice(&buf)?)?;
    }
    Ok(())
}

pub fn dispatch(
    tools: &[Value],
    cancel: &AtomicBool,
    id: &str,
    name: &str,
    args: Value,
    mut direct: impl FnMut(&str, &str, Value) -> Result<Value>,
) -> Result<Value> {
    ensure!(
        !id.is_empty() && !cancel.load(Ordering::Acquire),
        "本次调用已停止"
    );
    ensure!(
        tools.iter().any(|t| t["name"] == name),
        "本回合未登记该工具"
    );
    if name != NAME {
        return direct(id, name, args);
    }
    ensure!(
        !UNAVAILABLE.load(Ordering::Acquire),
        "当前仅提供原工具，请直接调用"
    );
    let allowed = tools
        .iter()
        .filter(|t| t["name"] != NAME)
        .collect::<Vec<_>>();
    let code = field(&args, "code");
    let query = field(&args, "query");
    ensure!(
        args.as_object().is_some_and(|o| o.len() == 1)
            && (!code.trim().is_empty() ^ !query.trim().is_empty())
            && code.len() <= 65536
            && query.len() <= 256,
        "请只传 code 或 query"
    );
    let mut completed = vec![];
    let run = (|| -> Result<Value> {
        let (bin, entry) = program()
            .context("缺少隔离程序")
            .inspect_err(|_| UNAVAILABLE.store(true, Ordering::Release))?;
        let mut child = Command::new(bin)
            .arg("--max-old-space-size=96")
            .arg(entry)
            .env_clear()
            .env("ELECTRON_RUN_AS_NODE", "1")
            .current_dir("/")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .inspect_err(|_| UNAVAILABLE.store(true, Ordering::Release))?;
        let input = child.stdin.take().unwrap();
        let output = child.stdout.take().unwrap();
        let (send, rx) = mpsc::sync_channel(1);
        let (tx, recv) = mpsc::sync_channel(1);
        let io = thread::spawn(move || exchange(input, output, rx, tx));
        let mut deadline = Instant::now() + Duration::from_secs(15);
        let result = (|| {
            send.send(json!({"tools":allowed,"code":code,"query":query}))?;
            let mut n = 0;
            let mut ready = false;
            loop {
                ensure!(!cancel.load(Ordering::Acquire), "回合已中断");
                ensure!(Instant::now() < deadline, "编排超时");
                let message = match recv.recv_timeout(Duration::from_millis(30)) {
                    Ok(v) => v,
                    Err(mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(_) => {
                        if !ready {
                            UNAVAILABLE.store(true, Ordering::Release);
                        }
                        bail!("隔离执行器已退出")
                    }
                };
                ensure!(!cancel.load(Ordering::Acquire), "回合已中断");
                if !ready {
                    ensure!(message["ready"] == true, "隔离器自检失败");
                    ready = true;
                    continue;
                }
                if let Some(result) = message.get("result") {
                    return Ok(result.clone());
                }
                if let Some(err) = message["error"].as_str() {
                    bail!("{}", redact(err))
                }
                n += 1;
                let op = field(&message, "tool");
                ensure!(
                    n <= 96 && query.is_empty() && allowed.iter().any(|t| t["name"] == op),
                    "编排调用越界"
                );
                ensure!(!cancel.load(Ordering::Acquire), "回合已中断");
                let key = format!("code-{}-{n}", sha(id));
                // 编排器同步等宿主返回，不把受单独计时的命令和检查算成脚本执行时间。
                let started = Instant::now();
                let reply = direct(&key, op, message["args"].clone());
                if matches!(op, "e0_command" | "e0_check" | "e0_read") {
                    deadline += started.elapsed();
                }
                let response = match reply {
                    Ok(v) => {
                        completed.push(op.to_owned());
                        if v["end_turn"] == true {
                            return Ok(json!({"end_turn":true,"completed":completed,"last":v}));
                        }
                        if let Some(control) = v.get("goal_control") {
                            return Ok(
                                json!({"goal_control":control,"completed":completed,"last":v}),
                            );
                        }
                        json!({"ok":true,"value":v})
                    }
                    Err(e) => json!({"ok":false,"error":redact(&e.to_string())}),
                };
                send.send(response)?;
            }
        })();
        drop(send);
        let _ = child.kill();
        let _ = child.wait();
        let _ = io.join();
        result
    })();
    run.map_err(|e| {
        anyhow::anyhow!(
            "{}。已回到原工具，请直接调用剩余步骤，勿重复已成功的操作 {:?}",
            e,
            completed
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unavailable_executor_keeps_direct_tools_and_no_recursion() -> Result<()> {
        let mut tools = vec![
            json!({"name":"e0_record_search"}),
            json!({"name":"e0_record_read"}),
            json!({"name":"e0_member_message"}),
        ];
        let original = tools.clone();
        UNAVAILABLE.store(true, Ordering::Release);
        prepare(&mut tools);
        let response = dispatch(
            &tools,
            &AtomicBool::new(false),
            "real",
            "e0_record_search",
            json!({"query":"a"}),
            |id, op, input| Ok(json!([id, op, input])),
        )?;
        let denied = dispatch(
            &tools,
            &AtomicBool::new(false),
            "real",
            "e0_code",
            json!({"code":"1"}),
            |_, _, _| unreachable!(),
        );
        UNAVAILABLE.store(false, Ordering::Release);
        assert_eq!(tools, original);
        assert_eq!(response, json!(["real","e0_record_search",{"query":"a"}]));
        assert!(denied.is_err());
        Ok(())
    }
}
