use super::*;
use std::os::unix::fs::DirBuilderExt;

const MANAGED: &str = "仅调用一次 layout 工具将合成布局的 lineY 设为 90，成功后回复结果。";
const MISSING: &str = "E3 阻塞，未发送。须独立核对原授权、双方历史回执及累计用量（每端最多三回合）、账号与模型、订阅余量、零额外费用及禁止付费回退的可信证明。回执不明不得重试。";

pub(crate) fn command(args: &[String]) -> Result<()> {
    match args {
        [flag] if flag == "--e3-check" || flag == "--e3-login" => {
            println!(
                "{}",
                json!({"Codex 原生程序":provider::native("codex").is_ok(),
                "Claude 原生程序":provider::native("claude").is_ok(),
                "有效用户":accounts::username().is_ok(),"Electron 与 SDK 桥":provider::claude_runtime().is_ok(),
                "允许发送":false})
            );
            if flag == "--e3-login" {
                println!("{}", accounts::e3_login());
            }
            println!("{MISSING}");
            Ok(())
        }
        [flag, provider, model, stage]
            if flag == "--e3-manual" && matches!(stage.as_str(), "direct" | "managed") =>
        {
            let result = attempt(provider, model, stage)?;
            if result["state"] == "completed" {
                println!(
                    "{}",
                    json!({"回合":result["turn"],"终稿":result["final"],"工具结果数":result["results"]})
                );
                return Ok(());
            }
            eprintln!("{}", result["reason"]);
            Err(MISSING.into())
        }
        _ => Err(
            "仅支持 --e3-check、--e3-login 或 --e3-manual <codex|claude> <模型> <direct|managed>"
                .into(),
        ),
    }
}

// 仅构造单次合成输入，不接受目录、正文、工具参数、费用声明或余额覆盖。
fn attempt(provider: &str, model: &str, stage: &str) -> Result<V> {
    let selection = json!({"provider":provider,"model":model});
    analysis::selection(&selection)?;
    let root = env::temp_dir()
        .canonicalize()?
        .join(format!("e0-e3-{}", id()));
    fs::DirBuilder::new().mode(0o700).create(&root)?;
    let result = prepare(&root, &selection, stage);
    // 仅回收已证明未交接的临时数据。出现未知回执时保留原库。
    if result.as_ref().is_ok_and(|v| v["blocked"] == true) {
        fs::remove_dir_all(&root)?;
    } else {
        eprintln!("请保留并核查原目录 {}", root.display());
    }
    result
}

fn prepare(root: &Path, selection: &V, stage: &str) -> Result<V> {
    let mut app = App::open(root.to_owned())?;
    let project = app.call(
        &json!({"project":"global","cmd":"project","body":{"name":"E3 合成演练"},"request":id()}),
    )?;
    let p = field(&project, "id", 64)?;
    let request = |cmd: &str, body: V| json!({"project":p,"cmd":cmd,"body":body,"request":id()});
    let task = app.call(&request("create", json!({"title":"合成任务"})))?;
    let mut body = json!({"id":task["id"],"rev":1,"provider":selection["provider"],"model":selection["model"]});
    let session = app.call(&request("openSession", body.clone()))?;
    let s = field(&session, "session", 64)?;
    let text = if stage == "managed" {
        app.call(&request(
            "remember",
            json!({"text":"合成偏好：布局保持紧凑"}),
        ))?;
        let memory = app.call(&request(
            "memorySearch",
            json!({"kind":"manual","query":"合成偏好"}),
        ))?;
        body["citation"] = memory[0].clone();
        let parts = flow::execution::inputs(&app.db, root, p, &body, MANAGED.into())?;
        let text = field(&parts[0], "data", 4800)?;
        if parts.len() != 1 || !text.contains("合成偏好：布局保持紧凑") {
            return Err("合成简报未绑定".into());
        }
        text.to_owned()
    } else {
        "仅回复合成回执，不使用工具。".to_owned()
    };
    let part = app.call(&request(
        "stagePart",
        json!({"session":s,"kind":"text","data":text}),
    ))?;
    let queue = request("queueMessage", json!({"session":s,"parts":[part["id"]]}));
    let queued = app.call(&queue)?;
    let mut dispatch = request(
        "dispatchMessage",
        json!({"session":s,"id":queued["id"],"revision":1}),
    );
    if stage == "direct" {
        dispatch["preview"] = json!(app.owner);
        dispatch["ticket"] = app.call(&dispatch)?["ticket"].clone();
        dispatch.as_object_mut().unwrap().remove("preview");
    }
    #[cfg(test)]
    if !isolated(root) {
        simulate(
            &app.db,
            field(selection, "provider", 16)?,
            field(selection, "model", 120)?,
            field(&queued, "id", 64)?,
        )?;
    }
    let result = app.call(&dispatch)?;
    if result["blocked"] != true {
        if stage == "managed" {
            let attempt = id();
            let writer = id();
            let owned = root.join(&attempt);
            fs::create_dir(&owned)?;
            fs::create_dir(owned.join("worker"))?;
            fs::write(owned.join("owner"), &attempt)?;
            let layout = owned.join("worker/layout.json");
            fs::write(&layout, workspace::BEFORE)?;
            let turn = ManagedTurn {
                root,
                native: false,
                resume: None,
                project: p,
                session: s,
                message: field(&queued, "id", 64)?,
                revision: 1,
                intent: field(&result, "intent", 64)?,
                provider: field(selection, "provider", 16)?,
                model: field(selection, "model", 120)?,
                attempt: &attempt,
                writer: &writer,
                control: board::control(&app.db, p)?.0,
                expires: now() + 120000,
                authorize: &|db, r| {
                    let parts = flow::execution::inputs(db, root, p, &body, MANAGED.into())?;
                    let loaded = session::load_parts(db, root, p, s, r.message, 1)?;
                    if r.writer != writer
                        || r.attempt != attempt
                        || r.intent != result["intent"]
                        || parts.len() != 1
                        || parts[0]["data"] != text
                        || loaded.len() != 1
                        || loaded[0]["kind"] != "text"
                        || loaded[0]["data"] != text
                    {
                        return Err("合成简报、正文或写入授权变化".into());
                    }
                    Ok(())
                },
            };
            turn.run(&app.db)?;
            if fs::read_to_string(layout)? != workspace::AFTER {
                return Err("布局交付不符".into());
            }
        } else {
            while app.runner.is_some() {
                app.pump()?;
                thread::sleep(Duration::from_millis(20));
            }
        }
    }
    let receipt = app.call(&request(
        "messageReceipt",
        json!({"session":s,"request":queue["request"]}),
    ))?;
    if result["blocked"] != true {
        let count = i64::from(stage == "managed");
        if receipt["state"] != "completed"
            || receipt["intent"] != result["intent"]
            || receipt["tools"] != count
            || receipt["results"] != count
            || receipt["final"].is_null()
            || receipt["turn"].is_null()
        {
            return Err("交付回执不全，禁止重发".into());
        }
        return Ok(receipt);
    }
    if receipt["preflight"] != result
        || receipt["state"] != "queued"
        || !receipt["intent"].is_null()
        || receipt["tools"] != 0
        || app.runner.is_some()
    {
        return Err("回执不明，禁止重发".into());
    }
    Ok(result)
}

#[test]
fn e3_entry() -> Result<()> {
    for provider in ["codex", "claude"] {
        for stage in ["direct", "managed"] {
            let blocked = attempt(provider, "fixture", stage)?;
            assert_eq!(blocked["provider"], provider);
            assert!(field(&blocked, "reason", 500)?.contains("订阅"));
        }
    }
    assert!(attempt("other", "fixture", "direct").is_err());
    assert!(attempt("codex", "--key", "direct").is_err());
    Ok(())
}

#[cfg(test)]
pub(crate) fn replay(root: &Path, provider: &str) -> Result<()> {
    for stage in ["direct", "managed"] {
        let receipt = prepare(
            root,
            &json!({"provider":provider,"model":format!("e3-{stage}")}),
            stage,
        )?;
        assert_eq!(receipt["answer"], "最终回复");
    }
    Ok(())
}
