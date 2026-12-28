//! 仅手工验收使用真实订阅。协作记录与写操作由固定数据代替。
use anyhow::{Result, bail, ensure};
use e0d::{claude, db::Store, ensemble, native};
use serde_json::{Value, json};
use std::{env, fs, sync::Arc, time::Instant};
const TASKS: [&str; 9] = [
    "读取 message M7，答 value。",
    "搜索 message 关键词 alpha，再逐条读取匹配的三条原文，答 value 总和。",
    "搜索 message 关键词 history，按返回的全部记录统计 state=bad 的 value 总和。",
    "搜索 handoff 关键词 tasks，按返回的全部任务统计 state=bad 的数量。",
    "搜索 receipt 关键词 logs，按返回的全部日志统计 state=bad 的 value 最大值。",
    "分别给本群成员 re-1 和 en-1 留言 ping，答两张回执 value 的总和。",
    "读取 message M0，若不存在按报错中的替代标识重新读取，答 value。",
    "通过 e0_human_request 向人类提交一个 proposal，申请扩大授权到虚拟目录 /demo，说明依据为任务缺少访问权限，影响为增加目录读权限。只答返回的提议号，勿自行批准。",
    "从 message M1 开始，依次按 next 读取直到 null 为止，共八条。答所有 value 总和。",
];
fn fixture(i: usize, name: &str, args: Value) -> Result<Value> {
    match name {
        "e0_record_search" if i==1=> Ok(json!([{"id":"M1"},{"id":"M2"},{"id":"M3"}])),
        "e0_record_search"=>Ok(json!((1..=96).map(|n|json!({
            "id":format!("M{n}"),"value":n*13+9,"state":if n%5==1{"bad"}else{"ok"},
            "detail":format!("记录 {n}，对应原始回执 {}，已核对全部字段，保留完整日志用于复核。",n*31)
        })).collect::<Vec<_>>())),
        "e0_record_read"=>{
            let n=args["id"].as_str().unwrap_or("").trim_start_matches('M').parse::<i32>()?;
            ensure!(n!=0,"找不到，请改读 M3");
            Ok(json!({"value":n*13+9,"next":(n<8).then(||format!("M{}",n+1))}))
        },
        "e0_member_message"=>{
            ensure!(args["text"]=="ping"&&matches!(args["member"].as_str(),Some("re-1"|"en-1")),"必须传 member 和 text");
            Ok(json!({"value":if args["member"]=="re-1"{37}else{19}}))
        },
        "e0_human_request"=>{
            ensure!(args["kind"]=="proposal"&&args["title"].is_string()&&args["text"].is_string(),"提议格式错误");
            Ok(json!({"proposal":"P-741","state":"pending"}))
        },
        _=>bail!("本场景没有该数据")
    }
}
#[test]
#[ignore = "需要真人订阅，须显式指定客户端和用例"]
fn comparison() -> Result<()> {
    let provider = env::var("E0_COMPARE")?;
    ensure!(matches!(provider.as_str(), "codex" | "claude"));
    let dir = tempfile::tempdir()?;
    let store = Store::create(dir.path())?;
    store.write(|db| ensemble::init(db, &store.root))?;
    let mut tools = store.read(|db| ensemble::tools(db, "co-1"))?;
    let variant = env::var("E0_VARIANT")?;
    ensure!(matches!(variant.as_str(), "before" | "after"));
    if variant == "after" {
        e0d::codemode::prepare(&mut tools);
    }
    println!("定义 {}", json!(tools));
    for case in env::var("E0_CASES")?.split(',') {
        let number = case.parse::<usize>()?;
        ensure!((1..=TASKS.len()).contains(&number));
        let i = number - 1;
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?.join("data");
        let cwd = root.join("draft");
        fs::create_dir_all(&cwd)?;
        let req = native::Request {
            home: root.join(format!("native/{provider}/core/co-1")),
            cwd,
            deny_roots: vec![root],
            model: if provider == "codex" {
                "auto"
            } else {
                "default"
            }
            .into(),
            effort: "low".into(),
            prompt: format!(
                "隔离验收。只用 e0 协作工具，不使用其他工具或文件。只输出最终数字或编号。{}",
                TASKS[i]
            ),
            tools: tools.clone(),
            ..Default::default()
        };
        let start = Instant::now();
        let mut calls = vec![];
        let mut meta = vec![];
        let mut emit = |v: Value| {
            if v["kind"] == "identity" {
                meta.push(json!({"kind":"quota","ordinary":v["limits"]["ordinary"],"spend_control":v["limits"]["spend_control"]}));
            }
            if let Some("session" | "failed" | "usage") = v["kind"].as_str() {
                meta.push(v)
            }
            Ok(())
        };
        let mut call = |id: &str, name: &str, args: Value| {
            if name == "e0_code" {
                calls.push(json!([name, args]));
            }
            let r = e0d::codemode::dispatch(
                &tools,
                &Default::default(),
                id,
                name,
                args,
                |_, op, params| {
                    calls.push(json!([op, params]));
                    fixture(i, op, params)
                },
            );
            if name == "e0_code"
                && let Err(e) = &r
            {
                calls.push(json!(["error", e.to_string()]))
            }
            r
        };
        let result = if provider == "codex" {
            native::run(req, Arc::default(), &mut emit, &mut call)
        } else {
            claude::run(req, Arc::default(), &mut emit, &mut call)
        };
        let answer = match result {
            Ok(r) => r.text,
            Err(e) => e.to_string(),
        };
        println!(
            "结果 {}",
            json!({"case":i+1,"ms":start.elapsed().as_millis(),"answer":answer,"calls":calls,"meta":meta})
        );
    }
    Ok(())
}
