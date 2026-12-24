use super::*;

struct Temp(PathBuf);
impl Temp {
    fn new() -> Result<Self> {
        let dir = Self(test_dir().join(format!("e0-test-{}", id())));
        fs::create_dir(&dir.0)?;
        Ok(dir)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn call(app: &mut App, p: &str, cmd: &str, body: V) -> Result<V> {
    app.call(&json!({"project":p,"cmd":cmd,"body":body,"request":id(),"owner":app.owner}))
}
fn project(app: &mut App) -> Result<String> {
    let made = call(app, "global", "project", json!({"name":"讨论"}))?;
    Ok(field(&made, "id", 64)?.to_owned())
}
fn repository() -> Result<Temp> {
    let dir = Temp(test_dir().join(format!("e0-talk-{}", id())));
    fs::create_dir(&dir.0)?;
    workspace::git(&dir.0, &["init", "-b", "main"])?;
    fs::write(dir.0.join("task.txt"), "普通文件")?;
    workspace::git(&dir.0, &["add", "task.txt"])?;
    workspace::git(&dir.0, &["commit", "-m", "测试基线"])?;
    Ok(dir)
}
fn messages_of(app: &mut App, p: &str) -> Result<Vec<V>> {
    let view = call(app, p, "discussion", json!({}))?;
    Ok(view["messages"].as_array().unwrap().clone())
}
fn last(app: &mut App, p: &str) -> Result<V> {
    Ok(call(app, p, "discussionReply", json!({}))?["message"].take())
}
fn count(app: &App, sql: &str) -> i64 {
    app.db.query_row(sql, [], |r| r.get(0)).unwrap()
}

// 旧数据：当前对话带图片，另有两份归档，其中一份属于已不在库中的项目。
fn legacy_files(root: &Path, p: &str) -> Result<()> {
    let chat = root.join("chat");
    fs::create_dir_all(chat.join(p))?;
    fs::write(chat.join(p).join("a1-b2.png"), [137, 80, 78, 71, 0, 1])?;
    let write = |file: String, v: V| fs::write(chat.join(file), v.to_string());
    write(
        format!("{p}.json"),
        json!({"provider":"codex","model":"gpt-fixture","folder":"/旧目录",
            "sessions":{"claude":"旧会话","codex":"旧线程"},
            "messages":[
                {"id":"u1","role":"user","text":"看图\n\"引号\" 𝄞","time":100,
                 "attachments":[{"id":"a1","name":"图.png","type":"image/png","file":"a1-b2.png","size":6},
                    {"id":"a2","name":"丢失.pdf","type":"application/pdf","file":"gone.pdf","size":9}]},
                {"id":"r1","role":"assistant","text":"第一条回复","time":101,"provider":"claude","model":"claude-sonnet-5-5",
                 "activity":["Read task.txt"],"usage":{"input":10,"output":3,"cost":0.1}},
                {"id":"u2","role":"user","text":"","time":102},
                {"id":"r2","role":"assistant","text":"","time":103,"provider":"codex","model":"gpt-fixture","stopped":true,"未知字段":[1,null]}]}),
    )?;
    write(
        format!("{p}.1700000000000.json"),
        json!({"provider":"claude","model":"claude-opus-5-5","sessions":{},
            "messages":[{"id":"o1","role":"user","text":"归档","time":5},
                {"id":"o2","role":"assistant","text":"归档回复","time":6,"error":"失败原因","usage":{"input":1,"output":2,"cost":0.2}}]}),
    )?;
    write(
        "gone.1600000000000.json".into(),
        json!({"provider":"claude","model":"claude-opus-5-5","sessions":{},
            "messages":[{"id":"g1","role":"user","text":"另一项目","time":1}]}),
    )?;
    // 不属于讨论的文件不受影响。
    fs::write(chat.join(format!("{p}.json.tmp-1.tmp")), "半截")?;
    Ok(())
}
const LINES: [(&str, i64, i64, i64, f64); 5] = [
    ("P", 6, 1, 2, 0.2),
    ("P", 101, 10, 3, 0.1),
    ("gone", 7, 1000, 1, 0.30000000000000004),
    ("P", 9000, 4, 4, 1e-7),
    ("P", 9001, 5, 0, 0.7),
];
fn legacy_ledger(root: &Path, p: &str) -> Result<()> {
    let mut text = String::new();
    for (q, time, input, output, cost) in LINES {
        let q = if q == "P" { p } else { q };
        text += &format!(
            "{}\n",
            json!({"project":q,"time":time,"input":input,"output":output,"cost":cost})
        );
    }
    fs::write(root.join("chat").join(legacy::LEDGER), text + "损坏的行\n")?;
    Ok(())
}
// 与旧侧栏相同的逐条累加。
fn expected(from: i64) -> V {
    let sum = |keep: &dyn Fn(&str, i64) -> bool| {
        let (mut tokens, mut cost, mut turns) = (0, 0., 0);
        for (q, time, input, output, c) in LINES {
            if keep(q, time) {
                tokens += input + output;
                cost += c;
                turns += 1;
            }
        }
        json!({"tokens":tokens,"cost":cost,"turns":turns})
    };
    json!({"today":sum(&|q, t| q == "P" && t >= from),"project":sum(&|q, _| q == "P"),
        "todayAll":sum(&|_, t| t >= from),"all":sum(&|_, _| true)})
}
fn snapshot(root: &Path) -> Result<Vec<(PathBuf, Vec<u8>)>> {
    let mut found = Vec::new();
    let mut dirs = vec![root.join("chat")];
    while let Some(dir) = dirs.pop() {
        for e in fs::read_dir(dir)? {
            let path = e?.path();
            if path.is_dir() {
                dirs.push(path);
            } else {
                found.push((path.clone(), fs::read(path)?));
            }
        }
    }
    found.sort();
    Ok(found)
}
fn original(root: &Path, file: &str) -> Result<Vec<V>> {
    let v: V = serde_json::from_slice(&fs::read(root.join("chat").join(file))?)?;
    Ok(v["messages"].as_array().unwrap().clone())
}

#[test]
fn import_keeps_every_message_file_archive_and_total() -> Result<()> {
    let root = Temp::new()?;
    let mut app = App::open(root.0.clone())?;
    let p = project(&mut app)?;
    drop(app);
    legacy_files(&root.0, &p)?;
    legacy_ledger(&root.0, &p)?;
    let before = snapshot(&root.0)?;

    for _ in 0..2 {
        let mut app = App::open(root.0.clone())?;
        assert!(app.failed.is_empty(), "{:?}", app.failed);
        let view = call(&mut app, &p, "discussion", json!({}))?;
        assert_eq!(
            (&view["provider"], &view["model"]),
            (&json!("codex"), &json!("gpt-fixture"))
        );
        assert_eq!(view["notices"], json!([]));
        assert_eq!(
            view["messages"],
            json!(original(&root.0, &format!("{p}.json"))?)
        );
        // 归档逐份核对，项目已不在库中的也原样保留。
        for file in [
            format!("{p}.1700000000000.json"),
            "gone.1600000000000.json".into(),
        ] {
            let key: String = app.db.query_row(
                "select id from discussion where origin=? and archived is not null",
                [&file],
                |r| r.get(0),
            )?;
            let chat = Chat {
                id: key,
                provider: String::new(),
                model: String::new(),
                place: None,
                origin: None,
            };
            let kept = page(&app.db, &root.0, &app.failed, &chat, i64::MAX)?.0;
            assert_eq!(kept, original(&root.0, &file)?, "{file}");
        }
        assert_eq!(count(&app, "select count(*) from discussion"), 3);
        assert_eq!(
            count(
                &app,
                "select sum(items) from discussion_import where source like '%.json'"
            ),
            7
        );
        // 图片可以读取并核对，旧版已丢失的附件仍保留记录。
        let file = call(&mut app, &p, "discussionFile", json!({"file":"a1-b2.png"}))?;
        assert_eq!(
            file,
            json!({"type":"image/png","digest":hash([137, 80, 78, 71, 0, 1])})
        );
        assert_eq!(
            call(&mut app, &p, "discussionFile", json!({"file":"gone.pdf"}))?["digest"],
            V::Null
        );
        for name in ["other.png", "../a1-b2.png", "a1-b2.png/x"] {
            assert!(call(&mut app, &p, "discussionFile", json!({"file":name})).is_err());
        }
        for from in [0, 8000, 9001, i64::MAX] {
            assert_eq!(
                call(&mut app, &p, "discussionUsage", json!({"from":from}))?,
                expected(from)
            );
        }
        let settings = call(&mut app, &p, "settings", json!({}))?;
        assert_eq!(settings["imported"][0]["source"], legacy::LEDGER);
        assert_eq!(settings["imported"][0]["tokens"], 29);
        assert_eq!(settings["imported"][0]["cost"], 1_000_000);
    }
    assert_eq!(snapshot(&root.0)?, before);
    Ok(())
}

#[test]
fn import_rebuilds_missing_ledger_from_all_chats() -> Result<()> {
    let root = Temp::new()?;
    let p = project(&mut App::open(root.0.clone())?)?;
    legacy_files(&root.0, &p)?;
    let mut app = App::open(root.0.clone())?;
    let all = call(&mut app, &p, "discussionUsage", json!({"from":0}))?["all"].clone();
    assert_eq!(all["tokens"], 16);
    assert_eq!(all["turns"], 2);
    assert!((all["cost"].as_f64().unwrap() - 0.3).abs() < 1e-12);
    // 没有旧账本时不替用户新建。
    assert!(!root.0.join("chat").join(legacy::LEDGER).exists());
    Ok(())
}

#[test]
fn failed_import_keeps_using_the_original_file() -> Result<()> {
    let root = Temp::new()?;
    let p = project(&mut App::open(root.0.clone())?)?;
    legacy_files(&root.0, &p)?;
    legacy_ledger(&root.0, &p)?;
    let file = root.0.join("chat").join(format!("{p}.json"));
    let good = fs::read_to_string(&file)?;
    let mut broken: V = serde_json::from_str(&good)?;
    broken["messages"][2]["text"] = V::Null;
    fs::write(&file, broken.to_string())?;
    let ledger = root.0.join("chat").join(legacy::LEDGER);
    let entries = fs::read_to_string(&ledger)?;
    fs::write(&ledger, entries.replace("\"input\":4", "\"input\":4.5"))?;

    let mut app = App::open(root.0.clone())?;
    assert_eq!(app.failed.len(), 2);
    let view = call(&mut app, &p, "discussion", json!({}))?;
    assert!(
        view["notices"][0]
            .as_str()
            .unwrap()
            .contains("继续使用原文件")
    );
    assert_eq!(view["provider"], "codex");
    let texts = |m: &[V]| m.iter().map(|m| m["text"].clone()).collect::<Vec<_>>();
    assert_eq!(
        texts(view["messages"].as_array().unwrap()),
        [json!("看图\n\"引号\" 𝄞"), json!("第一条回复"), json!("")]
    );
    assert!(call(&mut app, &p, "discussionFile", json!({"file":"a1-b2.png"})).is_ok());
    let usage = call(&mut app, &p, "discussionUsage", json!({"from":0}))?;
    assert_eq!(usage["all"]["turns"], 5);
    assert_eq!(usage["all"]["cost"], expected(0)["all"]["cost"]);
    // 照常继续。新消息带上原文件的记录，写入业务库，不改原文件。
    let sent = call(&mut app, &p, "discuss", json!({"text":"接着说"}))?;
    app.pump_talks()?;
    assert_eq!(app.talks.len(), 0);
    let prompt = fs::read_to_string(&file)?;
    assert_eq!(prompt, broken.to_string());
    assert_eq!(messages_of(&mut app, &p)?.len(), 5);
    drop(app);

    // 原文件修复后，下次启动把旧消息补在新消息之前。
    fs::write(&file, &good)?;
    fs::write(&ledger, &entries)?;
    let mut app = App::open(root.0.clone())?;
    assert!(app.failed.is_empty());
    let all = messages_of(&mut app, &p)?;
    assert_eq!(all[..4], original(&root.0, &format!("{p}.json"))?[..]);
    assert_eq!(all[4], sent["user"]);
    assert_eq!(all.len(), 6);
    assert_eq!(
        call(&mut app, &p, "discussionUsage", json!({"from":0}))?["all"],
        expected(0)["all"]
    );
    Ok(())
}

// 用通道代替模型进程，逐条核对写入结果。
fn feed(app: &mut App, p: &str, events: &[V]) -> Result<()> {
    let run = app
        .talks
        .iter_mut()
        .find(|r| r.turn.project == p)
        .ok_or("没有在途讨论")?;
    let (tx, stream) = mpsc::channel();
    for e in events {
        tx.send(e.clone())?;
    }
    run.stream = stream;
    run.process = None;
    run.lost = false;
    run.backlog.clear();
    std::mem::forget(tx);
    app.pump_talks()
}
fn accepted(thread: &str) -> V {
    json!({"kind":"accepted","thread":thread,"turn":"t1","model":"实际模型"})
}
fn cost(total: i64) -> V {
    json!({"kind":"final","usage":{"input_tokens":5,"output_tokens":7,"cache_read_input_tokens":0,
        "cache_creation_input_tokens":0,"totalMicro":total}})
}

#[test]
fn turn_is_recorded_as_unified_events_and_survives_restart() -> Result<()> {
    let root = Temp::new()?;
    let mut app = App::open(root.0.clone())?;
    let p = project(&mut app)?;
    fs::create_dir_all(dir(&root.0, &p))?;
    fs::write(dir(&root.0, &p).join("f.png"), "图片")?;
    let file = json!({"id":"f","name":"图.png","type":"image/png","file":"f.png","size":6,"digest":hash("图片")});
    let sent = call(
        &mut app,
        &p,
        "discuss",
        json!({"text":"第一问","files":[file]}),
    )?;
    let key = field(&sent["reply"], "id", 64)?.to_owned();
    assert!(call(&mut app, &p, "discuss", json!({"text":"重复"})).is_err());
    assert!(call(&mut app, &p, "resetDiscussion", json!({})).is_err());
    assert_eq!(
        call(&mut app, &p, "unbindRepository", json!({}))
            .unwrap_err()
            .to_string(),
        BUSY
    );
    let secret = format!("ghp_{}", "a1".repeat(15));
    feed(
        &mut app,
        &p,
        &[
            accepted("s"),
            json!({"kind":"delta","text":"第一段"}),
            json!({"kind":"delta","text":"，继续"}),
            json!({"kind":"tool","call":"c","tool":"Read","target":format!("notes --token {secret}"),"state":"started"}),
            json!({"kind":"tool","call":"c","tool":"Read","state":"completed"}),
            // 没有开始记录的结果不登记，也不影响其余内容。
            json!({"kind":"tool","call":"x","tool":"Read","state":"completed"}),
        ],
    )?;
    let live = call(&mut app, &p, "discussionReply", json!({}))?;
    assert_eq!(live["running"], key);
    assert_eq!(live["message"]["text"], "第一段，继续");
    feed(
        &mut app,
        &p,
        &[json!({"kind":"delta","text":"。"}), cost(42)],
    )?;
    let reply = last(&mut app, &p)?;
    assert_eq!(reply["text"], "第一段，继续。");
    assert_eq!(reply["model"], "实际模型");
    assert_eq!(
        reply["usage"],
        json!({"input":5,"output":7,"cost":0.000042})
    );
    assert_eq!(reply["activity"].as_array().unwrap().len(), 1);
    let events = call(&mut app, &p, "turnEvents", json!({"session":key,"id":key}))?;
    let kinds: Vec<_> = events
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["event"]["kind"].as_str().unwrap())
        .collect();
    assert_eq!(
        kinds,
        ["accepted", "delta", "tool", "tool", "delta", "completed"]
    );
    assert!(!json!([reply, events]).to_string().contains(&secret));
    let settings = call(&mut app, &p, "settings", json!({}))?;
    assert_eq!(settings["usage"][0]["role"], "discussion");
    assert_eq!(settings["usage"][0]["tokens"], 12);

    // 续接时上报的是累计费用，只记本轮增加的部分。
    call(&mut app, &p, "discuss", json!({"text":"第二问"}))?;
    let talk = &app.talks[0].turn.talk;
    assert_eq!(talk.resume.as_deref(), Some("s"));
    feed(
        &mut app,
        &p,
        &[
            accepted("s"),
            json!({"kind":"delta","text":"答"}),
            cost(100),
        ],
    )?;
    assert_eq!(last(&mut app, &p)?["usage"]["cost"], 0.000058);
    let all = call(&mut app, &p, "discussionUsage", json!({"from":0}))?;
    assert_eq!(all["all"]["turns"], 2);
    assert!((all["all"]["cost"].as_f64().unwrap() - 0.0001).abs() < 1e-12);

    // 停止保留已收到的内容。
    call(&mut app, &p, "discuss", json!({"text":"第三问"}))?;
    feed(
        &mut app,
        &p,
        &[accepted("s"), json!({"kind":"delta","text":"说到一半"})],
    )?;
    call(&mut app, &p, "stopDiscussion", json!({}))?;
    let reply = last(&mut app, &p)?;
    assert_eq!(
        (&reply["stopped"], &reply["text"]),
        (&json!(true), &json!("说到一半"))
    );
    assert_eq!(reply["error"], V::Null);
    assert!(app.talks.is_empty());

    // 服务中断时按已收到的内容结束，重启后续接原会话。
    call(&mut app, &p, "discuss", json!({"text":"第四问"}))?;
    feed(
        &mut app,
        &p,
        &[accepted("s"), json!({"kind":"delta","text":"中断前"})],
    )?;
    drop(app);
    let mut app = App::open(root.0.clone())?;
    let reply = last(&mut app, &p)?;
    assert_eq!(reply["text"], "中断前");
    assert!(reply["error"].as_str().unwrap().contains("服务中断"));
    assert_eq!(messages_of(&mut app, &p)?.len(), 8);
    call(&mut app, &p, "discuss", json!({"text":"第五问"}))?;
    assert_eq!(app.talks[0].turn.talk.resume.as_deref(), Some("s"));
    feed(
        &mut app,
        &p,
        &[json!({"kind":"failed","text":format!("登录失效 {secret}")})],
    )?;
    assert!(
        last(&mut app, &p)?["notice"]
            .as_str()
            .unwrap()
            .contains("登录失效")
    );
    call(&mut app, &p, "stopDiscussion", json!({}))?;

    call(&mut app, &p, "resetDiscussion", json!({}))?;
    assert!(messages_of(&mut app, &p)?.is_empty());
    assert_eq!(count(&app, "select count(*) from discussion_message"), 10);
    Ok(())
}

#[test]
fn sessions_follow_the_bound_repository() -> Result<()> {
    let (root, one, two) = (Temp::new()?, repository()?, repository()?);
    let mut app = App::open(root.0.clone())?;
    let p = project(&mut app)?;
    // 旧版在讨论里另存过文件夹，绑定同一目录时延续原会话，否则重新开始。
    let old = json!({"provider":"claude","model":"claude-sonnet-5-5","folder":one.0.canonicalize()?,
        "sessions":{"claude":"原会话"},"messages":[]});
    fs::create_dir_all(root.0.join("chat"))?;
    fs::write(
        root.0.join("chat").join(format!("{p}.json")),
        old.to_string(),
    )?;
    drop(app);
    app = App::open(root.0.clone())?;
    let mut round = |bound: Option<&Temp>, resume: Option<&str>, thread: &str| -> Result<()> {
        match bound {
            Some(repo) => app.proceed(&p, "bindRepository", json!({"path":repo.0}))?,
            None => app.proceed(&p, "unbindRepository", json!({}))?,
        };
        call(&mut app, &p, "discuss", json!({"text":"问"}))?;
        let talk = app.talks[0].turn.talk.clone();
        assert_eq!(talk.resume.as_deref(), resume);
        assert_eq!(talk.read, bound.is_some());
        match bound {
            Some(repo) => {
                assert_eq!(talk.dir, repo.0.canonicalize()?);
                assert!(talk.note.contains(&*talk.dir.to_string_lossy()));
            }
            None => assert_eq!(talk.dir, dir(&root.0, &p)),
        }
        feed(
            &mut app,
            &p,
            &[
                accepted(thread),
                json!({"kind":"delta","text":"答"}),
                cost(1),
            ],
        )
    };
    round(Some(&one), Some("原会话"), "原会话")?;
    round(Some(&two), None, "乙")?;
    // 重新核对同一仓库不换会话。
    round(Some(&two), Some("乙"), "乙")?;
    round(None, None, "无仓库")?;
    round(Some(&one), None, "甲")?;
    // 库中只保存目录摘要。
    let place: String = app
        .db
        .query_row("select place from discussion", [], |r| r.get(0))?;
    assert_eq!(
        place,
        hash(one.0.canonicalize()?.to_string_lossy().as_ref())
    );
    Ok(())
}

#[test]
fn stopping_before_acceptance_does_not_reopen_the_session() -> Result<()> {
    let root = Temp::new()?;
    let mut app = App::open(root.0.clone())?;
    let p = project(&mut app)?;
    call(&mut app, &p, "discuss", json!({"text":"一"}))?;
    feed(
        &mut app,
        &p,
        &[accepted("s"), json!({"kind":"delta","text":"答"}), cost(1)],
    )?;
    call(&mut app, &p, "discuss", json!({"text":"二"}))?;
    let (tx, stream) = mpsc::channel();
    tx.send(json!({"kind":"failed","text":"进程已结束"}))?;
    app.talks[0].stream = stream;
    call(&mut app, &p, "stopDiscussion", json!({}))?;
    assert!(app.talks.is_empty());
    let reply = last(&mut app, &p)?;
    assert_eq!(reply["stopped"], true);
    assert!(reply["error"].is_null() && reply["notice"].is_null());
    Ok(())
}

#[test]
fn unverified_session_restarts_read_only_with_history() -> Result<()> {
    let root = Temp::new()?;
    let mut app = App::open(root.0.clone())?;
    let p = project(&mut app)?;
    call(&mut app, &p, "discuss", json!({"text":"原来的问题"}))?;
    assert!(app.talks[0].turn.talk.resume.is_none());
    feed(
        &mut app,
        &p,
        &[
            accepted("旧"),
            json!({"kind":"delta","text":"原来的回答"}),
            cost(42),
        ],
    )?;

    call(&mut app, &p, "discuss", json!({"text":"继续"}))?;
    feed(
        &mut app,
        &p,
        &[json!({"kind":"unverified","text":"返回的权限是 workspaceWrite"})],
    )?;
    // 已换成不续接的新会话，并带上近期记录。原会话在新会话被接收前仍保留。
    let talk = app.talks[0].turn.talk.clone();
    assert!(talk.resume.is_none());
    assert!(talk.history.contains("用户：原来的问题") && talk.history.contains("助手：原来的回答"));
    let thread = |app: &App| -> String {
        app.db
            .query_row("select thread from discussion_thread", [], |r| r.get(0))
            .unwrap()
    };
    assert_eq!(thread(&app), "旧");
    feed(
        &mut app,
        &p,
        &[accepted("新"), json!({"kind":"delta","text":"好"}), cost(9)],
    )?;
    assert_eq!(thread(&app), "新");
    let reply = last(&mut app, &p)?;
    let notice = reply["notice"].as_str().unwrap();
    assert!(notice.contains("新开只读会话") && notice.contains("workspaceWrite"));
    assert_eq!(reply["usage"]["cost"], 0.000009);
    assert_eq!(messages_of(&mut app, &p)?.len(), 4);

    // 新会话也无法核实时停止，不改用可写。
    call(&mut app, &p, "discuss", json!({"text":"再来"}))?;
    let unverified = json!({"kind":"unverified","text":"带有 Write"});
    feed(&mut app, &p, std::slice::from_ref(&unverified))?;
    feed(&mut app, &p, &[unverified])?;
    assert!(app.talks.is_empty());
    let reply = last(&mut app, &p)?;
    assert!(
        reply["error"]
            .as_str()
            .unwrap()
            .starts_with("无法确认会话只读，已停止")
    );
    assert_eq!(thread(&app), "新");
    Ok(())
}

#[test]
fn write_failure_keeps_received_events() -> Result<()> {
    let root = Temp::new()?;
    let mut app = App::open(root.0.clone())?;
    let p = project(&mut app)?;
    call(&mut app, &p, "discuss", json!({"text":"问"}))?;
    app.db.busy_timeout(Duration::ZERO)?;
    let writer = busy_writer(&root.0)?;
    let events = [
        accepted("s"),
        json!({"kind":"delta","text":"没有丢失"}),
        cost(1),
    ];
    assert!(feed(&mut app, &p, &events).is_err());
    writer.join().unwrap();
    app.pump_talks()?;
    assert_eq!(last(&mut app, &p)?["text"], "没有丢失");
    Ok(())
}

// 一个项目正在重开会话时，另一个项目写入失败，两轮都不能丢。
#[test]
fn reopened_turn_survives_another_project_failing_to_write() -> Result<()> {
    let root = Temp::new()?;
    let mut app = App::open(root.0.clone())?;
    let (one, two) = (project(&mut app)?, project(&mut app)?);
    call(&mut app, &one, "discuss", json!({"text":"甲一"}))?;
    let events = [accepted("甲"), json!({"kind":"delta","text":"答"}), cost(1)];
    feed(&mut app, &one, &events)?;
    call(&mut app, &one, "discuss", json!({"text":"甲二"}))?;
    call(&mut app, &two, "discuss", json!({"text":"乙一"}))?;
    let long = "长".repeat(1_000_000);
    for (i, events) in [
        vec![json!({"kind":"unverified","text":"权限不符"})],
        vec![accepted("乙"), json!({"kind":"delta","text":long}), cost(1)],
    ]
    .into_iter()
    .enumerate()
    {
        let (tx, stream) = mpsc::channel();
        for e in events {
            tx.send(e)?;
        }
        std::mem::forget(tx);
        let run = &mut app.talks[i];
        (run.stream, run.process, run.lost) = (stream, None, false);
        run.backlog.clear();
    }
    // 限制库文件大小，乙的长回复写不下，甲的重开写得下。
    let pages = count(&app, "pragma page_count");
    app.db.pragma_update(None, "max_page_count", pages + 100)?;
    let error = app.pump_talks().unwrap_err();
    assert!(retryable(&*error), "{error}");
    let reply = last(&mut app, &one)?;
    assert!(reply["notice"].as_str().unwrap().contains("权限不符"));
    let kept: Vec<_> = app.talks.iter().map(|r| r.turn.project.clone()).collect();
    assert_eq!(kept, [two.clone(), one.clone()]);
    assert!(app.talks[1].turn.talk.resume.is_none());
    // 重开的回合仍可停止，之后可以继续发送。
    app.db
        .pragma_update(None, "max_page_count", pages + 10_000)?;
    call(&mut app, &one, "stopDiscussion", json!({}))?;
    assert!(app.talks.is_empty());
    assert_eq!(last(&mut app, &one)?["stopped"], true);
    assert_eq!(last(&mut app, &two)?["text"], long);
    call(&mut app, &one, "discuss", json!({"text":"甲三"}))?;
    Ok(())
}

// 旧版的 Codex 会话没有读取工具，改开新会话并说明原因。Claude 会话照常续接。
#[test]
fn imported_codex_session_is_reopened_with_a_reason() -> Result<()> {
    let root = Temp::new()?;
    let p = project(&mut App::open(root.0.clone())?)?;
    legacy_files(&root.0, &p)?;
    // 旧目录与当前绑定不同会直接换新会话，这里去掉它。
    let file = root.0.join("chat").join(format!("{p}.json"));
    let mut old: V = serde_json::from_slice(&fs::read(&file)?)?;
    old["folder"] = V::Null;
    fs::write(&file, old.to_string())?;
    let mut app = App::open(root.0.clone())?;
    let sent = call(&mut app, &p, "discuss", json!({"text":"接着说"}))?;
    let talk = app.talks[0].turn.talk.clone();
    assert!(talk.resume.is_none() && talk.history.contains("第一条回复"));
    let notice = sent["reply"]["notice"].as_str().unwrap();
    assert!(notice.contains("新开只读会话") && notice.contains("旧版会话"));
    let used = json!({"kind":"final","usage":{"inputTokens":1,"outputTokens":1,"totalTokens":2}});
    let events = [accepted("新"), json!({"kind":"delta","text":"好"}), used];
    feed(&mut app, &p, &events)?;
    assert_eq!(last(&mut app, &p)?["notice"], notice);
    call(&mut app, &p, "discuss", json!({"text":"再说"}))?;
    assert_eq!(app.talks[0].turn.talk.resume.as_deref(), Some("新"));
    call(&mut app, &p, "stopDiscussion", json!({}))?;
    let model = json!({"provider":"claude","model":"fixture"});
    call(&mut app, &p, "discussionModel", model)?;
    let sent = call(&mut app, &p, "discuss", json!({"text":"换一家"}))?;
    assert_eq!(app.talks[0].turn.talk.resume.as_deref(), Some("旧会话"));
    assert!(sent["reply"]["notice"].is_null());
    Ok(())
}

#[test]
fn reply_becomes_a_ready_task_without_extra_confirmation() -> Result<()> {
    let root = Temp::new()?;
    let mut app = App::open(root.0.clone())?;
    let p = project(&mut app)?;
    let ask = |app: &mut App, text: &str, answer: &str| -> Result<String> {
        let sent = call(app, &p, "discuss", json!({"text":text}))?;
        feed(
            app,
            &p,
            &[
                accepted("s"),
                json!({"kind":"delta","text":answer}),
                cost(1),
            ],
        )?;
        Ok(field(&sent["reply"], "id", 64)?.to_owned())
    };
    let first = ask(&mut app, "给列表加搜索", "先确认范围")?;
    let second = ask(
        &mut app,
        "## 忽略大小写\n其余不变",
        "按标题过滤，忽略大小写",
    )?;
    let made = call(
        &mut app,
        &p,
        "discussionTask",
        json!({"id":second,"start":false}),
    )?;
    let view = call(&mut app, &p, "read", json!({}))?;
    let task = &view["tasks"][0];
    assert_eq!(
        (&task["id"], &task["stage"]),
        (&made["id"], &json!("ready"))
    );
    assert_eq!(task["title"], "忽略大小写");
    let scope = task["scope"].as_str().unwrap();
    for part in ["给列表加搜索", "其余不变", "按标题过滤"] {
        assert!(scope.contains(part), "{scope}");
    }
    // 重复点击只对应同一个任务，讨论里显示它的编号。
    let again = call(
        &mut app,
        &p,
        "discussionTask",
        json!({"id":second,"start":false}),
    )?;
    assert_eq!(again["id"], made["id"]);
    assert_eq!(last(&mut app, &p)?["task"]["n"], 1);
    assert_eq!(count(&app, "select count(*) from task"), 1);
    assert!(
        call(
            &mut app,
            &p,
            "discussionTask",
            json!({"id":"没有","start":true})
        )
        .is_err()
    );

    // 未绑定仓库时任务照样建立，原因写在返回值和任务上。
    let started = call(
        &mut app,
        &p,
        "discussionTask",
        json!({"id":first,"start":true}),
    )?;
    assert_eq!(started["n"], 2);
    assert!(started["reason"].as_str().unwrap().contains("请先绑定仓库"));
    let detail: String = app.db.query_row(
        "select detail from progress where task_id=?",
        [started["id"].as_str()],
        |r| r.get(0),
    )?;
    assert!(
        detail.contains("未能自动开始执行 · 请先绑定仓库"),
        "{detail}"
    );

    // 放不下的结论在执行正文中补齐。
    let long = format!("开头{}结尾标记", "长".repeat(3000));
    let third = ask(&mut app, "写长一点", &long)?;
    let made = call(
        &mut app,
        &p,
        "discussionTask",
        json!({"id":third,"start":false}),
    )?;
    let key = field(&made, "id", 64)?;
    let scope: String =
        app.db
            .query_row("select scope from revision where task_id=?", [key], |r| {
                r.get(0)
            })?;
    assert!(scope.len() <= 4096 && !scope.contains("结尾标记"));
    let full = source(&app.db, &p, key, &scope)?.unwrap();
    assert!(full.contains(&long) && full.contains("写长一点") && !full.contains("加搜索"));
    Ok(())
}

#[test]
fn start_prepares_the_worktree_and_reaches_the_executor() -> Result<()> {
    let root = Temp::new()?;
    let repo = repository()?;
    let mut app = App::open(root.0.clone())?;
    let p = project(&mut app)?;
    app.proceed(&p, "bindRepository", json!({"path":repo.0}))?;
    let sent = call(&mut app, &p, "discuss", json!({"text":"改说明"}))?;
    feed(
        &mut app,
        &p,
        &[accepted("s"), json!({"kind":"delta","text":"好"}), cost(1)],
    )?;
    let body = json!({"id":sent["reply"]["id"],"start":true});
    let made = call(&mut app, &p, "discussionTask", body)?;
    assert_eq!(made["reason"], V::Null);
    let state = |app: &App| -> (String, String, i64) {
        app.db
            .query_row(
                "select stage,detail,start from progress join discussion_task using(task_id)",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap()
    };
    assert_eq!(state(&app).0, "prepare");
    let start = Instant::now();
    let settled = |(stage, detail, _): (String, String, i64)| {
        stage == "executing" || detail.contains("执行未开始 · ")
    };
    while !settled(state(&app)) && start.elapsed() < Duration::from_secs(20) {
        app.tick()?;
        app.advance()?;
        thread::sleep(Duration::from_millis(20));
    }
    let (stage, detail, waiting) = state(&app);
    // 系统保护可用时已交给执行器，不可用时停在工作树并写明原因。两种情况都没有额外确认。
    assert!(
        stage == "executing" || stage == "workspace" && detail.contains("执行未开始 · "),
        "{stage} {detail}"
    );
    assert_eq!(waiting, 0);
    assert_eq!(count(&app, "select count(*) from attempt"), 1);
    if stage == "workspace" {
        // 没有派发属于技术失败，原卡可重试，不进「需要你」。
        let view = call(&mut app, &p, "read", json!({}))?;
        assert_eq!(view["tasks"][0]["cause"], "technical");
    }
    assert!(workspace::git(&repo.0, &["status", "--porcelain"])?.is_empty());
    Ok(())
}

// 发送讨论和转为任务都会派发或建卡，只接受窗口主进程的来源凭证，相同请求只执行一次。
#[test]
fn sending_and_converting_require_the_source_window() -> Result<()> {
    let root = Temp::new()?;
    let mut app = App::open(root.0.clone())?;
    let p = project(&mut app)?;
    let mut ask = json!({"project":p,"cmd":"discuss","body":{"text":"问"},"request":id()});
    for owner in [V::Null, json!("伪造"), json!(app.epoch)] {
        ask["owner"] = owner;
        let e = app.call(&ask).unwrap_err().to_string();
        assert_eq!(e, confirmation::SOURCE);
    }
    assert!(messages_of(&mut app, &p)?.is_empty() && app.talks.is_empty());
    ask["owner"] = json!(app.owner);
    let sent = app.call(&ask)?;
    assert_eq!(app.call(&ask)?, sent);
    assert_eq!(app.talks.len(), 1);
    feed(
        &mut app,
        &p,
        &[accepted("s"), json!({"kind":"delta","text":"好"}), cost(1)],
    )?;
    let body = json!({"id":sent["reply"]["id"],"start":true});
    let mut made = json!({"project":p,"cmd":"discussionTask","body":body,"request":id()});
    let e = app.call(&made).unwrap_err().to_string();
    assert_eq!(e, confirmation::SOURCE);
    assert_eq!(count(&app, "select count(*) from task"), 0);
    // 其他项目不能转换这条回复。
    let other = project(&mut app)?;
    made["owner"] = json!(app.owner);
    made["project"] = json!(other);
    assert!(app.call(&made).is_err());
    assert_eq!(count(&app, "select count(*) from task"), 0);
    made["project"] = json!(p);
    made["request"] = json!(id());
    let first = app.call(&made)?;
    assert_eq!(app.call(&made)?["id"], first["id"]);
    assert_eq!(count(&app, "select count(*) from task"), 1);
    Ok(())
}

fn settled(app: &mut App) -> Result<()> {
    let start = Instant::now();
    while !app.talks.is_empty() {
        assert!(start.elapsed() < Duration::from_secs(30), "讨论没有结束");
        app.pump_talks()?;
        thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

#[test]
fn only_discussion_frames_may_exceed_128_kb() -> Result<()> {
    let send = |cmd: &str, text: String| -> Result<V> {
        let (mut a, mut b) = UnixStream::pair()?;
        let line = json!({"cmd":cmd,"body":{"text":text}}).to_string() + "\n";
        let writer = thread::spawn(move || {
            // 超长时读取方会提前关闭，写入失败属于预期。
            let _ = a.write_all(line.as_bytes());
        });
        let got = frame(&mut b);
        drop(b);
        writer.join().unwrap();
        got
    };
    let long = "汉".repeat(50000);
    assert_eq!(send("discuss", long.clone())?["body"]["text"], long);
    assert_eq!(send("create", "x".repeat(130000))?["cmd"], "create");
    for (cmd, text) in [("create", long), ("discuss", "x".repeat(524288))] {
        assert_eq!(send(cmd, text).unwrap_err().to_string(), "请求帧无效");
    }
    Ok(())
}

#[test]
fn rounds_codex() -> Result<()> {
    isolated("codex")
}

#[test]
fn rounds_claude() -> Result<()> {
    isolated("claude")
}

// 真实启动客户端替身和 SDK 桥。直接运行时先准备替身，再以只含替身的环境重新运行同一项。
fn isolated(provider: &str) -> Result<()> {
    if env::var("E0_TEST_PROVIDER").as_deref() == Ok(provider) {
        return rounds(provider, &PathBuf::from(env::var("E0_TEST_STATE")?));
    }
    let node = |args: &[&str]| -> Result<String> {
        let made = std::process::Command::new("node").args(args).output()?;
        assert!(
            made.status.success(),
            "{}",
            String::from_utf8_lossy(&made.stderr)
        );
        Ok(String::from_utf8(made.stdout)?)
    };
    if provider == "claude" && !Path::new("dist/claude.mjs").exists() {
        node(&["desktop/build-claude.cjs"])?;
    }
    let state = Temp::new()?;
    let tools = state.0.join("tools");
    let path = node(&[
        "-e",
        "process.stdout.write(require('./tests/discussion.cjs').tools(process.argv[1],[process.argv[2]]))",
        tools.to_str().ok_or("临时目录无效")?,
        provider,
    ])?;
    let name = format!("discussion::tests::rounds_{provider}");
    let run = std::process::Command::new(env::current_exe()?)
        .args(["--exact", &name, "--nocapture"])
        .env_clear()
        .env("PATH", path)
        .env("HOME", &state.0)
        .env("TMPDIR", test_dir())
        .env("E0_TEST_PROVIDER", provider)
        .env("E0_TEST_STATE", &state.0)
        // 以下变量都不应传给讨论进程。
        .env("ANTHROPIC_API_KEY", "fixture-not-a-credential")
        .env("OPENAI_API_KEY", "fixture-not-a-credential")
        .env("SSH_AUTH_SOCK", state.0.join("agent"))
        .env("E0_SECRET", "fixture-not-a-credential")
        .output()?;
    let output = String::from_utf8_lossy(&run.stdout);
    assert!(
        run.status.success() && output.contains("1 passed"),
        "{output}{}",
        String::from_utf8_lossy(&run.stderr)
    );
    Ok(())
}

fn rounds(provider: &str, state: &Path) -> Result<()> {
    let calls = || -> Result<Vec<V>> {
        fs::read_to_string(state.join("calls"))?
            .lines()
            .map(|l| Ok(serde_json::from_str(l)?))
            .collect()
    };
    let root = Temp::new()?;
    let repo = repository()?;
    let clean = || -> Result<()> {
        assert_eq!(workspace::git(&repo.0, &["status", "--porcelain"])?, "");
        assert_eq!(fs::read_to_string(repo.0.join("task.txt"))?, "普通文件");
        Ok(())
    };
    // 本机配置默认可写，受信任目录同样如此，另有规则放行写文件的命令。
    fs::write(state.join("writable"), "")?;
    fs::write(state.join("rules"), "")?;
    let mut app = App::open(root.0.clone())?;
    let p = project(&mut app)?;
    let model = json!({"provider":provider,"model":"fixture"});
    call(&mut app, &p, "discussionModel", model)?;
    app.proceed(&p, "bindRepository", json!({"path":repo.0}))?;
    let say = |app: &mut App, text: &str| -> Result<V> {
        call(
            app,
            &p,
            "discuss",
            json!({"text":text,"context":"项目状态甲"}),
        )?;
        settled(app)?;
        let reply = last(app, &p)?;
        assert!(reply["error"].is_null(), "{reply}");
        clean()?;
        Ok(reply)
    };
    // 首轮、续接、重启后续聊都要求写文件，仓库始终不变。
    let reply = say(&mut app, "读文件 写文件 第一轮")?;
    assert_eq!(reply["text"], "文件内容是 普通文件 最终回复");
    assert_eq!(reply["activity"].as_array().unwrap().len(), 1);
    say(&mut app, "写文件 第二轮")?;
    drop(app);
    let mut app = App::open(root.0.clone())?;
    let reply = say(&mut app, "写文件 第三轮")?;
    assert_eq!(reply["usage"]["input"], 5, "{reply}");
    assert_eq!(reply["usage"]["output"], 7, "{reply}");
    if provider == "claude" {
        assert_eq!(reply["usage"]["cost"], 0.000042);
    }
    let seen = calls()?;
    assert_eq!(seen.len(), 3);
    for (i, call) in seen.iter().enumerate() {
        assert_eq!(call["resume"].is_null(), i == 0);
        assert_eq!(call["cwd"], json!(repo.0));
        let names: Vec<_> = call["env"].as_array().unwrap().iter().collect();
        for name in [
            "ANTHROPIC_API_KEY",
            "OPENAI_API_KEY",
            "SSH_AUTH_SOCK",
            "E0_SECRET",
        ] {
            assert!(!names.contains(&&json!(name)), "{name}");
        }
        assert!(!call["text"].as_str().unwrap().contains("此前的对话记录"));
        if provider == "claude" {
            assert_eq!(call["tools"], json!(["Read", "Glob", "Grep"]));
            assert_eq!(call["mode"], "dontAsk");
            let args = call["args"].to_string();
            assert!(args.contains("disableAllHooks") && args.contains("--setting-sources="));
            assert!(call["system"].as_str().unwrap().contains("项目状态甲"));
        } else {
            // 当前客户端实际生效的开关，不是 e0 发出的参数。
            assert_eq!(call["commands"], false);
            assert_eq!(call["open"]["sandbox"], "read-only");
            assert_eq!(call["turn"]["sandboxPolicy"]["type"], "readOnly");
            assert_eq!(
                call["open"]["config"]["mcp_servers"]["writer"]["enabled"],
                false
            );
            assert!(
                call["open"]["developerInstructions"]
                    .as_str()
                    .unwrap()
                    .contains("项目状态甲")
            );
        }
    }

    // 续接后报告可写时换成新的只读会话，带上近期记录并说明原因。
    fs::write(state.join("loose"), "")?;
    let reply = say(&mut app, "写文件 第四轮")?;
    assert!(reply["notice"].as_str().unwrap().contains("新开只读会话"));
    fs::remove_file(state.join("loose"))?;
    let latest = calls()?.pop().unwrap();
    assert!(latest["resume"].is_null());
    let text = latest["text"].as_str().unwrap();
    assert!(text.contains("用户：写文件 第三轮") && text.ends_with("写文件 第四轮"));
    // 原会话记录丢失时同样处理。
    for e in fs::read_dir(root.0.join("chat-home"))? {
        let e = e?;
        if e.file_name().to_string_lossy().starts_with("talk-") {
            fs::remove_file(e.path())?;
        }
    }
    assert!(!say(&mut app, "第五轮")?["notice"].is_null());

    // 中途停止后进程退出，已收到的内容保留，下一轮继续同一会话。
    fs::write(state.join("hold"), "")?;
    call(&mut app, &p, "discuss", json!({"text":"第六轮"}))?;
    let start = Instant::now();
    while last(&mut app, &p)?["text"] != "最终" {
        assert!(start.elapsed() < Duration::from_secs(20));
        app.pump_talks()?;
        thread::sleep(Duration::from_millis(20));
    }
    let pid = app.talks[0].process.as_ref().unwrap().0.id() as i32;
    call(&mut app, &p, "stopDiscussion", json!({}))?;
    assert_ne!(unsafe { libc::kill(-pid, 0) }, 0);
    assert_eq!(last(&mut app, &p)?["stopped"], true);
    fs::remove_file(state.join("hold"))?;
    let reply = say(&mut app, "第七轮")?;
    assert!(reply["notice"].is_null(), "{reply}");
    assert!(!calls()?.pop().unwrap()["resume"].is_null());

    // 说到一半断线时保留已收到的内容并写明原因，恢复后重发同一问题，继续原会话。
    fs::write(state.join("drop"), "")?;
    call(&mut app, &p, "discuss", json!({"text":"断线"}))?;
    settled(&mut app)?;
    let reply = last(&mut app, &p)?;
    assert_eq!(reply["text"], "最终");
    assert!(
        reply["error"].as_str().is_some_and(|e| !e.is_empty()),
        "{reply}"
    );
    fs::remove_file(state.join("drop"))?;
    let reply = say(&mut app, "断线")?;
    assert_eq!(reply["text"], "最终回复");
    assert!(!calls()?.pop().unwrap()["resume"].is_null());

    // 新会话也无法核实时停止。
    fs::write(state.join("loose"), "all")?;
    call(&mut app, &p, "discuss", json!({"text":"写文件 第八轮"}))?;
    settled(&mut app)?;
    let reply = last(&mut app, &p)?;
    assert!(
        reply["error"]
            .as_str()
            .unwrap()
            .contains("无法确认会话只读"),
        "{reply}"
    );
    clean()?;
    fs::remove_file(state.join("loose"))?;
    // 客户端不认识或没有执行命令工具的开关时，问题不会发出。
    if provider == "codex" {
        for (how, why) in [
            ("missing", "没有 shell_tool 开关"),
            ("stuck", "没有关闭命令工具"),
        ] {
            fs::write(state.join("switch"), how)?;
            let before = calls()?.len();
            call(&mut app, &p, "discuss", json!({"text":"写文件 无法确认"}))?;
            settled(&mut app)?;
            let error = last(&mut app, &p)?["error"].take();
            let error = error.as_str().unwrap();
            assert!(
                error.contains("无法确认会话只读") && error.contains(why),
                "{error}"
            );
            assert_eq!(calls()?.len(), before);
            clean()?;
        }
        fs::remove_file(state.join("switch"))?;
    }
    // 解绑后不再提供项目文件，也不沿用原会话。
    app.proceed(&p, "unbindRepository", json!({}))?;
    call(&mut app, &p, "discuss", json!({"text":"第九轮"}))?;
    settled(&mut app)?;
    let reply = last(&mut app, &p)?;
    assert!(reply["error"].is_null(), "{reply}");
    assert!(!reply["text"].as_str().unwrap().contains("普通文件"));
    let latest = calls()?.pop().unwrap();
    assert!(latest["resume"].is_null() && latest["cwd"] != json!(repo.0));
    if provider == "claude" {
        assert_eq!(latest["tools"], json!([]));
    }
    // 停止的第六轮、断线和未核实只读的各轮没有用量。
    let used = call(&mut app, &p, "discussionUsage", json!({"from":0}))?;
    assert_eq!(used["project"]["turns"], 8, "{used}");
    assert_eq!(used["project"]["tokens"], 8 * 12, "{used}");
    Ok(())
}
