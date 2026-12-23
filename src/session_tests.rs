use super::*;

struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}
fn call(app: &mut App, p: &V, cmd: &str, b: V) -> Result<V> {
    app.call(&json!({"project":p,"cmd":cmd,"body":b,"request":id()}))
}
#[test]
fn durable_session() -> Result<()> {
    let tmp = Temp(test_dir().join(id()));
    fs::create_dir(&tmp.0)?;
    let mut app = App::open(tmp.0.clone())?;
    let p = call(
        &mut app,
        &json!("global"),
        "project",
        json!({"name":"演练"}),
    )?["id"]
        .clone();
    let t = call(&mut app, &p, "create", json!({"title":"会话"}))?["id"].clone();
    let s = call(
        &mut app,
        &p,
        "openSession",
        json!({"id":t,"rev":1,"provider":"codex","model":"fixture"}),
    )?["session"]
        .clone();
    let sessions = call(&mut app, &p, "sessions", json!({}))?;
    assert_eq!(sessions[0]["session"], s);
    assert_eq!(
        sessions[0]["target"],
        format!("fixture:{}:1", t.as_str().unwrap())
    );
    let absent = call(
        &mut app,
        &p,
        "sessions",
        json!({"target":"fixture:other:1"}),
    )?;
    assert_eq!(absent, json!([]));
    let mut parts = vec![];
    for (kind, data) in [
        ("text", " 甲 "),
        ("image", "ff00"),
        ("text", "乙"),
        ("audio", "0001"),
        ("video", "0203"),
    ] {
        parts.push(
            call(
                &mut app,
                &p,
                "stagePart",
                json!({"session":s,"kind":kind,"data":data}),
            )?["id"]
                .clone(),
        );
    }
    let queue = json!({"project":p,"cmd":"queueMessage","request":"首条","body":{"session":s,"parts":parts}});
    let first = app.call(&queue)?;
    let m = &first["id"];
    let mut b = json!({"id":t,"rev":1,"source":{"session":s,"id":m,"revision":1}});
    let inputs = |app: &App, b: &V| {
        flow::execution::inputs(&app.db, &tmp.0, p.as_str().unwrap(), b, "任务".into())
    };
    let mixed = inputs(&app, &b)?;
    assert_eq!(
        session::prompt(&mixed)?,
        "任务\n补充要求： 甲 【image 仅本地保留】乙【audio 仅本地保留】【video 仅本地保留】"
    );
    assert_eq!(mixed[1]["data"], "ff00");
    b["rev"] = json!(2);
    assert!(inputs(&app, &b).is_err());
    b["rev"] = json!(1);
    parts.reverse();
    let edit = json!({"session":s,"id":m,"revision":1,"parts":parts});
    call(&mut app, &p, "editMessage", edit.clone())?;
    assert!(call(&mut app, &p, "editMessage", edit).is_err());
    assert!(inputs(&app, &b).is_err());
    let second = call(
        &mut app,
        &p,
        "queueMessage",
        json!({"session":s,"parts":parts}),
    )?;
    let next = json!({"session":s,"id":second["id"],"revision":1});
    assert!(call(&mut app, &p, "dispatchMessage", next.clone()).is_err());
    let target = json!({"session":s,"id":m,"revision":2});
    let sent = call(&mut app, &p, "dispatchMessage", target.clone())?;
    drop(app);
    let mut app = App::open(tmp.0.clone())?;
    assert_eq!(app.call(&queue)?, first);
    let detail = call(
        &mut app,
        &p,
        "messageReceipt",
        json!({"session":s,"request":"首条"}),
    )?;
    assert_eq!(detail["state"], "unknown");
    for (key, expected) in parts.iter().zip(["0203", "0001", "乙", "ff00", " 甲 "]) {
        assert_eq!(
            call(&mut app, &p, "readPart", json!({"session":s,"id":key}))?["data"],
            expected
        );
    }
    assert_eq!(detail["parts"], json!(parts));
    assert_eq!(
        call(
            &mut app,
            &p,
            "messageReceipt",
            json!({"session":s,"request":"首条","revision":1})
        )?["parts"],
        queue["body"]["parts"]
    );
    assert!(call(&mut app, &p, "dispatchMessage", target.clone()).is_err());
    let mut event = json!({"session":s,"id":m,"revision":2,"intent":sent["intent"],"kind":"accepted","model":"fixture","turn":"一"});
    let mut bad = event.clone();
    bad["intent"] = json!("旧交接");
    assert!(call(&mut app, &p, "sessionEvent", bad).is_err());
    call(&mut app, &p, "sessionEvent", event.clone())?;
    let cursor = call(&mut app, &p, "read", json!({}))?["cursor"].clone();
    event["kind"] = json!("tool");
    event["tool"] = json!("检查");
    for i in 0..10 {
        event["call"] = json!(i.to_string());
        for state in ["started", "completed"] {
            event["state"] = json!(state);
            event["text"] = json!(format!("记录{i}"));
            call(&mut app, &p, "sessionEvent", event.clone())?;
            call(&mut app, &p, "sessionEvent", event.clone())?;
        }
    }
    let feed = call(&mut app, &p, "read", json!({"after":cursor}))?;
    assert_eq!(feed["partial"], true);
    assert_eq!(feed["feed"].as_array().unwrap().len(), 20);
    event["kind"] = json!("final");
    event["text"] = json!("终稿");
    call(&mut app, &p, "sessionEvent", event)?;
    call(&mut app, &p, "cancelMessage", next)?;
    drop(app);
    let mut app = App::open(tmp.0.clone())?;
    let history = call(&mut app, &p, "sessionHistory", json!({"session":s}))?;
    assert_eq!(history[0]["state"], "cancelled");
    assert_eq!(history[1]["state"], "completed");
    let detail = call(
        &mut app,
        &p,
        "messageReceipt",
        json!({"session":s,"request":"首条"}),
    )?;
    assert_eq!(detail["answer"], "终稿");
    assert_eq!(detail["tools"], 10);
    assert_eq!(detail["results"], 10);
    assert_eq!(detail["events"], 22);
    let facts = call(&mut app, &p, "turnEvents", json!({"session":s,"id":m}))?;
    assert!(facts[1]["ref"].is_string());
    assert_ne!(facts[1]["ref"], facts[2]["ref"]);
    assert_eq!(facts[2]["event"]["text"], "记录0");
    Ok(())
}

#[test]
fn proof_and_pagination() -> Result<()> {
    let tmp = Temp(test_dir().join(id()));
    fs::create_dir(&tmp.0)?;
    let mut app = App::open(tmp.0.clone())?;
    let p = call(
        &mut app,
        &json!("global"),
        "project",
        json!({"name":"隔离"}),
    )?["id"]
        .clone();
    let t = call(&mut app, &p, "create", json!({"title":"对账"}))?["id"].clone();
    let open = json!({"id":t,"rev":1,"provider":"claude","model":"fixture"});
    let s = call(&mut app, &p, "openSession", open.clone())?["session"].clone();
    let other = call(&mut app, &p, "openSession", open)?["session"].clone();
    let staged = call(
        &mut app,
        &p,
        "stagePart",
        json!({"session":s,"kind":"text","data":" 原文 "}),
    )?;
    let k = &staged["id"];
    let body = json!({"session":s,"parts":[k]});
    assert!(
        call(
            &mut app,
            &p,
            "queueMessage",
            json!({"session":other,"parts":[k]})
        )
        .is_err()
    );
    let msg = call(&mut app, &p, "queueMessage", body.clone())?;
    let m = &msg["id"];
    let target = json!({"session":s,"id":m,"revision":1});
    let mut edit = target.clone();
    edit["parts"] = json!([k, id()]);
    assert!(call(&mut app, &p, "editMessage", edit).is_err());
    let send = json!({"cmd":"dispatchMessage","project":p,"body":target,"request":id()});
    let first = app.call(&send)?;
    assert_eq!(app.call(&send)?["duplicate"], true);
    let mut e = json!({"session":s,"id":m,"revision":1,"intent":first["intent"],"kind":"unknown"});
    call(&mut app, &p, "sessionEvent", e.clone())?;
    e["kind"] = json!("notDelivered");
    assert!(call(&mut app, &p, "sessionEvent", e.clone()).is_err());
    e["proof"] = json!("模拟供应商确认未接收");
    call(&mut app, &p, "sessionEvent", e.clone())?;
    let retry = call(&mut app, &p, "dispatchMessage", target)?;
    assert_eq!(first["request"], retry["request"]);
    assert_ne!(first["intent"], retry["intent"]);
    e = json!({"session":s,"id":m,"revision":1,"intent":first["intent"],"kind":"accepted","turn":"首轮","model":"fixture"});
    assert!(call(&mut app, &p, "sessionEvent", e.clone()).is_err());
    e["intent"] = retry["intent"].clone();
    call(&mut app, &p, "sessionEvent", e.clone())?;
    e["kind"] = json!("delta");
    e["seq"] = json!(2);
    e["text"] = json!("分片");
    assert!(call(&mut app, &p, "sessionEvent", e.clone()).is_err());
    for seq in 1..=41 {
        e["seq"] = json!(seq);
        call(&mut app, &p, "sessionEvent", e.clone())?;
    }
    drop(app);
    let mut app = App::open(tmp.0.clone())?;
    let events = call(
        &mut app,
        &p,
        "turnEvents",
        json!({"session":s,"id":m,"after":40}),
    )?;
    assert_eq!(events[3]["event"]["seq"], 41);
    assert_eq!(
        call(&mut app, &p, "sessionHistory", json!({"session":s}))?[0]["phase"],
        "reconciling"
    );
    e["kind"] = json!("final");
    call(&mut app, &p, "sessionEvent", e)?;
    for _ in 0..51 {
        call(&mut app, &p, "queueMessage", body.clone())?;
    }
    let page = call(&mut app, &p, "sessionHistory", json!({"session":s}))?;
    assert_eq!(page[49]["ordinal"], 3);
    assert_eq!(
        call(
            &mut app,
            &p,
            "sessionHistory",
            json!({"session":s,"before":3})
        )?[1]["id"],
        *m
    );
    let read = json!({"session":s,"id":k});
    assert_eq!(
        call(&mut app, &p, "readPart", read.clone())?["data"],
        " 原文 "
    );
    let head = call(
        &mut app,
        &p,
        "sessionHistory",
        json!({"session":s,"before":3}),
    )?[0]["id"]
        .clone();
    fs::write(
        tmp.0.join(format!("part-{}", k.as_str().unwrap())),
        " 篡改 ",
    )?;
    assert!(call(&mut app, &p, "readPart", read).is_err());
    assert!(
        call(
            &mut app,
            &p,
            "dispatchMessage",
            json!({"session":s,"id":head,"revision":1})
        )
        .is_err()
    );
    app.db.execute(
        "insert into board_grant(project,allowed) values(?,0)",
        [p.as_str()],
    )?;
    assert!(call(&mut app, &p, "turnEvents", json!({"session":s,"id":m})).is_err());
    Ok(())
}

#[test]
fn analysis_revisions_survive_restart() -> Result<()> {
    let tmp = Temp(test_dir().join(id()));
    fs::create_dir(&tmp.0)?;
    let mut app = App::open(tmp.0.clone())?;
    let p = call(
        &mut app,
        &json!("global"),
        "project",
        json!({"name":"分析"}),
    )?["id"]
        .clone();
    let t = call(&mut app, &p, "create", json!({"title":"修订"}))?["id"].clone();
    let approved = |app: &mut App, cmd: &str, body: V, request: &str| -> Result<V> {
        let mut req =
            json!({"project":p,"cmd":cmd,"body":body,"request":request,"preview":app.owner});
        let ticket = app.call(&req)?["ticket"].clone();
        req.as_object_mut().unwrap().remove("preview");
        req["ticket"] = ticket;
        app.call(&req)
    };
    for i in 0..13 {
        let entry = approved(
            &mut app,
            "ask",
            json!({"id":t,"rev":1,"question":"初稿","provider":"codex","model":"fixture"}),
            &i.to_string(),
        )?;
        if i == 0 {
            approved(
                &mut app,
                "reviseQuestion",
                json!({"id":entry["id"],"messageRev":1,"question":"改稿"}),
                "修订",
            )?;
        }
        call(&mut app, &p, "interrupt", json!({"id":entry["id"]}))?;
    }
    drop(app);
    let mut app = App::open(tmp.0.clone())?;
    let latest = call(&mut app, &p, "history", json!({"id":t}))?;
    let older = call(
        &mut app,
        &p,
        "history",
        json!({"id":t,"before":latest[11]["id"]}),
    )?;
    assert_eq!(older.as_array().unwrap().len(), 1);
    assert_eq!(older[0]["request"], "0");
    assert_eq!(older[0]["question"], "改稿");
    for (rev, text) in [(1, "初稿"), (2, "改稿")] {
        let v = call(
            &mut app,
            &p,
            "history",
            json!({"id":t,"request":"0","messageRev":rev}),
        )?;
        assert_eq!(v[0]["question"], text);
    }
    Ok(())
}

fn managed_fixture(app: &mut App, provider: &str) -> Result<(V, V, V)> {
    let p = call(app, &json!("global"), "project", json!({"name":"受管演练"}))?["id"].clone();
    let t = call(app, &p, "create", json!({"title":"受管连线"}))?["id"].clone();
    let s = call(
        app,
        &p,
        "openSession",
        json!({"id":t,"rev":1,"provider":provider,"model":"fixture"}),
    )?["session"]
        .clone();
    let part = call(
        app,
        &p,
        "stagePart",
        json!({"session":s,"kind":"text","data":"修改连线"}),
    )?;
    let m = call(
        app,
        &p,
        "queueMessage",
        json!({"session":s,"parts":[part["id"]]}),
    )?;
    let target = json!({"session":s,"id":m["id"],"revision":1});
    let sent = call(app, &p, "dispatchMessage", target.clone())?;
    Ok((p, target, sent))
}

#[test]
fn failed_tool_blocks_final() -> Result<()> {
    let tmp = Temp(test_dir().join(id()));
    fs::create_dir(&tmp.0)?;
    let mut app = App::open(tmp.0.clone())?;
    let (p, mut e, sent) = managed_fixture(&mut app, "codex")?;
    e["intent"] = sent["intent"].clone();
    e["turn"] = json!("r");
    e["model"] = json!("fixture");
    e["kind"] = json!("accepted");
    call(&mut app, &p, "sessionEvent", e.clone())?;
    e["kind"] = json!("tool");
    e["call"] = json!("c");
    e["tool"] = json!("layout");
    for state in ["started", "failed"] {
        e["state"] = json!(state);
        call(&mut app, &p, "sessionEvent", e.clone())?;
    }
    e["kind"] = json!("final");
    e["text"] = json!("错误成功");
    assert!(call(&mut app, &p, "sessionEvent", e).is_err());
    Ok(())
}

// 由 tests/managed.test.cjs 以全新环境和仅含模拟供应商的 PATH 启动。
#[test]
#[ignore = "需要隔离供应商和已构建的 SDK"]
fn managed_roundtrip() -> Result<()> {
    let provider = env::var("E0_TEST_PROVIDER")?;
    let key = match provider.as_str() {
        "codex" => "OPENAI_API_KEY",
        "claude" => "ANTHROPIC_API_KEY",
        _ => return Err("无模拟供应商".into()),
    };
    assert_eq!(env::var(key)?, "fixture-not-a-credential");
    assert_eq!(
        Path::new(&env::var("PATH")?).canonicalize()?.parent(),
        Some(env::temp_dir().canonicalize()?.as_path())
    );
    let synthetic = Temp(test_dir().join(id()));
    fs::create_dir(&synthetic.0)?;
    e3::replay(&synthetic.0, &provider)?;
    for model in [
        "fixture",
        "bounds",
        "order",
        "duplicate",
        "failure",
        "revoked",
        "startup",
        "missing-window",
        "drift",
        "restart",
        "idle",
    ] {
        if provider != "codex" && matches!(model, "missing-window" | "drift") {
            continue;
        }
        eprintln!("演练 {provider} {model}");
        let tmp = Temp(test_dir().join(id()));
        fs::create_dir(&tmp.0)?;
        let mut app = App::open(tmp.0.clone())?;
        let p = call(
            &mut app,
            &json!("global"),
            "project",
            json!({"name":"演练"}),
        )?["id"]
            .clone();
        let t = call(&mut app, &p, "create", json!({"title":"受管演练"}))?["id"].clone();
        let s = call(
            &mut app,
            &p,
            "openSession",
            json!({"id":t,"rev":1,"provider":provider,"model":model}),
        )?["session"]
            .clone();
        let part = call(
            &mut app,
            &p,
            "stagePart",
            json!({"session":s,"kind":"text","data":"合成输入"}),
        )?;
        let queue = json!({"project":p,"cmd":"queueMessage","request":"原号","body":{"session":s,"parts":[part["id"]]}});
        let queued = app.call(&queue)?;
        let target = json!({"session":s,"id":queued["id"],"revision":1});
        let sent = call(&mut app, &p, "dispatchMessage", target.clone())?;
        let attempt = id();
        let writer = id();
        let owned = tmp.0.join(&attempt);
        fs::create_dir_all(owned.join("worker"))?;
        fs::write(owned.join("owner"), &attempt)?;
        let layout = owned.join("worker/layout.json");
        fs::write(&layout, workspace::BEFORE)?;
        if model == "failure" {
            fs::write(owned.join("managed-writer"), "其他写者")?;
        }
        let authorize = |db: &Db, r: &ManagedTurn<'_>| -> Result<()> {
            if r.writer != writer
                || r.attempt != attempt
                || r.intent != sent["intent"]
                || (model == "startup" && db.is_autocommit())
                || (model == "revoked"
                    && db
                        .prepare("select 1 from tool where turn_id=?")?
                        .exists([r.message])?)
            {
                return Err("写入已撤权".into());
            }
            Ok(())
        };
        let project = p.as_str().unwrap();
        let turn = ManagedTurn {
            root: &tmp.0,
            native: false,
            resume: None,
            project,
            session: s.as_str().unwrap(),
            message: field(&queued, "id", 64)?,
            revision: 1,
            intent: field(&sent, "intent", 64)?,
            provider: &provider,
            model,
            attempt: &attempt,
            writer: &writer,
            control: board::control(&app.db, project)?.0,
            expires: now() + if model == "idle" { 3500 } else { 15000 },
            authorize: &authorize,
        };
        let receipt = |app: &mut App| {
            call(
                app,
                &p,
                "messageReceipt",
                json!({"session":s,"request":"原号"}),
            )
        };
        if model == "restart" {
            // 合成接收后尚无终稿的持久状态，模拟宿主中断，跳过正常退出处理。
            let tx = app.db.unchecked_transaction()?;
            tx.execute(
                "update intent set action='sendManaged' where intent_id=?",
                [turn.intent],
            )?;
            let accepted = json!({"kind":"accepted","intent":turn.intent,"turn":"断点","revision":1,"model":model,"attempt":attempt,"writer":writer});
            session::event(
                &tx,
                t.as_str().unwrap(),
                model,
                turn.message,
                "sending",
                &accepted,
                "sendManaged",
            )?;
            tx.commit()?;
            drop(app);
            let mut app = App::open(tmp.0.clone())?;
            assert_eq!(receipt(&mut app)?["phase"], "reconciling");
            assert!(turn.run(&app.db).is_err());
            assert!(call(&mut app, &p, "dispatchMessage", target).is_err());
            continue;
        }
        // 只在原有离线供应商夹具上核验预留与受管回合，模拟值不能进入服务。
        assert_eq!(e3::simulate(&app.db, &provider, model, turn.message)?, 1);
        let result = turn.run(&app.db);
        if model == "fixture" {
            result?
        } else {
            assert!(result.is_err());
        }
        assert!(turn.run(&app.db).is_err());
        let detail = receipt(&mut app)?;
        let facts = call(&mut app, &p, "turnEvents", target.clone())?;
        let facts = facts.as_array().unwrap();
        for row in facts {
            let e = &row["event"];
            assert_eq!(e["intent"], turn.intent);
            assert_eq!(e["writer"], writer);
            assert_eq!(e["attempt"], attempt);
        }
        let last = &facts.last().unwrap()["event"]["kind"];
        assert_eq!(
            last,
            match model {
                "missing-window" | "drift" => "blocked",
                "startup" => "unknown",
                "fixture" => "final",
                _ => "interrupted",
            }
        );
        if matches!(model, "failure" | "revoked") {
            assert_eq!(facts[facts.len() - 2]["event"]["state"], "failed");
        }
        let fake = json!({"session":s,"id":queued["id"],"intent":turn.intent,"revision":1,"kind":"notDelivered","proof":"手工"});
        assert!(call(&mut app, &p, "sessionEvent", fake).is_err());
        let wrote = matches!(model, "fixture" | "duplicate" | "idle");
        assert_eq!(
            fs::read_to_string(layout)?,
            if wrote {
                workspace::AFTER
            } else {
                workspace::BEFORE
            }
        );
        let count = i64::from(wrote || matches!(model, "failure" | "revoked"));
        assert_eq!(detail["tools"], count);
        assert_eq!(detail["results"], count);
        assert_eq!(
            detail["phase"],
            match model {
                "fixture" => "completed",
                "missing-window" | "drift" => "cancelled",
                "startup" => "unknown",
                _ => "reconciling",
            }
        );
        assert_eq!(
            detail["answer"],
            if model == "fixture" {
                json!("最终回复")
            } else {
                V::Null
            }
        );
        if model == "idle" {
            assert!(now() < turn.expires + 2000);
        }
        drop(app);
        let mut app = App::open(tmp.0.clone())?;
        assert_eq!(app.call(&queue)?, queued);
        assert_eq!(receipt(&mut app)?, detail);
        assert!(turn.run(&app.db).is_err());
        assert!(call(&mut app, &p, "dispatchMessage", target).is_err());
    }
    Ok(())
}

#[test]
fn mesh_attribution_survives_replay() -> Result<()> {
    let tmp = Temp(test_dir().join(id()));
    fs::create_dir(&tmp.0)?;
    let mut app = App::open(tmp.0.clone())?;
    let p = call(
        &mut app,
        &json!("global"),
        "project",
        json!({"name":"关系测试"}),
    )?["id"]
        .clone();
    let project = p.as_str().unwrap();
    let t = call(&mut app, &p, "create", json!({"title":"同一卡两次会话"}))?["id"].clone();
    let first = board::snapshot(&app.db, project, &json!({}))?;
    assert!(first["feed"][0]["source"].is_null());
    let mut expected = vec![];
    for name in ["codex", "claude"] {
        let s = call(
            &mut app,
            &p,
            "openSession",
            json!({"id":t,"rev":1,"provider":name,"model":"fixture"}),
        )?["session"]
            .clone();
        let part = call(
            &mut app,
            &p,
            "stagePart",
            json!({"session":s,"kind":"text","data":"关系测试"}),
        )?;
        let msg = call(
            &mut app,
            &p,
            "queueMessage",
            json!({"session":s,"parts":[part["id"]]}),
        )?;
        expected.push((s, msg["id"].clone()));
    }
    drop(app);
    let app = App::open(tmp.0.clone())?;
    let v = board::snapshot(&app.db, project, &json!({"after":first["cursor"]}))?;
    assert_eq!(v["partial"], true);
    for (i, (s, m)) in expected.iter().rev().enumerate() {
        let e = &v["feed"][i];
        assert_eq!(e["target"], t);
        assert_eq!(e["source"]["session"], *s);
        assert_eq!(e["source"]["turn"], *m);
        assert_eq!(e["source"]["state"], "queued");
    }
    Ok(())
}

#[test]
fn w3_worker_commit_visible_before_notification() -> Result<()> {
    let tmp = Temp(test_dir().join(id()));
    fs::create_dir(&tmp.0)?;
    let mut app = App::open(tmp.0.clone())?;
    let (p, mut e, sent) = managed_fixture(&mut app, "codex")?;
    let project = p.as_str().unwrap();
    let task = call(&mut app, &p, "read", json!({}))?["tasks"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let message = field(&e, "id", 64)?.to_owned();
    let writer = Db::open(tmp.0.join("business.db"))?;
    storage::configure(&writer)?;
    call(&mut app, &p, "ready", json!({"id":task,"rev":1}))?;
    let s = field(&e, "session", 64)?;
    let attempt = id();
    app.db.execute(
        "insert into attempt values(?1,?2,?3,1,?4,1,?5,null,'running','manual')",
        params![
            attempt,
            project,
            task,
            board::control(&app.db, project)?.0,
            s
        ],
    )?;
    app.db.execute(
        "insert into operation values(?,?,?,null,'executing',null,0)",
        params![attempt, project, task],
    )?;
    app.db.execute("update session set attempt_id=?,controller='managed:'||substr(controller,9) where session_id=?",params![attempt,s])?;
    app.db
        .execute("update model set role='executor' where binding_id=?", [s])?;
    board::state(&app.db, project, &task, "executing", "交接中")?;
    let old = version(&app.db)?;
    let tx = writer.unchecked_transaction()?;
    tx.execute(
        "update intent set action='sendManaged' where target=?",
        [&message],
    )?;
    e["intent"] = sent["intent"].clone();
    e["kind"] = json!("accepted");
    e["turn"] = json!("本轮");
    e["model"] = json!("fixture");
    session::event(
        &tx,
        &task,
        "fixture",
        &message,
        "sending",
        &e,
        "sendManaged",
    )?;
    assert_eq!(old, version(&app.db)?);
    assert_eq!(
        session::read(&app.db, &tmp.0, project, "turnEvents", &e)?,
        Some(json!([]))
    );
    tx.commit()?;
    assert_ne!(old, version(&app.db)?);
    let view = call(&mut app, &p, "read", json!({}))?;
    assert_eq!(
        view["tasks"][0]["managed"]["id"], message,
        "{}",
        view["tasks"][0]
    );
    assert_eq!(view["tasks"][0]["detail"], "受管执行 · fixture 已接收");
    assert_eq!(view["tasks"][0]["executor"]["session"], e["session"]);
    assert_eq!(view["tasks"][0]["executor"]["provider"], "codex");
    assert!(call(&mut app, &p, "sessionEvent", e.clone()).is_err());
    let cursor = call(&mut app, &p, "read", json!({}))?["cursor"].clone();
    e["kind"] = json!("delta");
    e["seq"] = json!(1);
    e["text"] = json!("正文");
    e["turn"] = json!("旧轮");
    let tx = writer.unchecked_transaction()?;
    assert!(
        session::event(
            &tx,
            &task,
            "fixture",
            &message,
            "accepted",
            &e,
            "sendManaged"
        )
        .is_err()
    );
    e["turn"] = json!("本轮");
    session::event(
        &tx,
        &task,
        "fixture",
        &message,
        "accepted",
        &e,
        "sendManaged",
    )?;
    tx.commit()?;
    let view = call(&mut app, &p, "read", json!({"after":cursor}))?;
    assert_eq!(view["partial"], true);
    assert_eq!(view["feed"][0]["text"], "受管执行 · 正文");
    assert_eq!(view["feed"][0]["source"]["session"], e["session"]);
    assert_eq!(view["feed"][0]["source"]["turn"], message);
    assert_eq!(view["feed"][0]["source"]["attempt"], attempt);
    assert_eq!(view["feed"][0]["source"]["provider"], "codex");
    assert_eq!(view["progress"][0]["detail"], "受管执行 · 正文");
    assert_eq!(
        call(&mut app, &p, "turnEvents", e)?[1]["event"]["text"],
        "正文"
    );
    Ok(())
}

#[test]
fn w3_slow_reader_does_not_hold_stop() -> Result<()> {
    let responses = replies();
    let controls = replies();
    let mut slow = Vec::new();
    for _ in 0..4 {
        let (a, b) = UnixStream::pair()?;
        slow.push(b);
        responses.try_send((a, json!("x".repeat(2_000_000))))?;
    }
    let (tx, rx) = mpsc::sync_channel(2);
    tx.send((0, json!({"cmd":"read"})))?;
    tx.send((1, json!({"cmd":"cancel"})))?;
    assert_eq!(
        next_request(&rx, &mut Default::default(), Duration::ZERO)
            .unwrap()
            .0,
        1
    );
    let (a, mut b) = UnixStream::pair()?;
    b.set_read_timeout(Some(Duration::from_secs(1)))?;
    controls.try_send((a, json!({"ok":true})))?;
    assert_eq!(frame(&mut b)?["ok"], true);
    Ok(())
}

#[test]
fn n4_usage_windows() -> Result<()> {
    let tmp = Temp(test_dir().join(id()));
    fs::create_dir(&tmp.0)?;
    let mut app = App::open(tmp.0.clone())?;
    let p = call(
        &mut app,
        &json!("global"),
        "project",
        json!({"name":"账目"}),
    )?["id"]
        .clone();
    let project = p.as_str().unwrap();
    let task = call(&mut app, &p, "create", json!({"title":"计量"}))?["id"].clone();
    call(&mut app, &p, "bot", json!({"enabled":true}))?;
    call(
        &mut app,
        &p,
        "domain",
        json!({"name":"协作","purpose":"补充"}),
    )?;
    let view = call(&mut app, &p, "read", json!({}))?;
    for bot in view["bots"].as_array().unwrap() {
        call(
            &mut app,
            &p,
            "role",
            json!({"id":task,"rev":1,"bot":bot["id"],"role":"assist","context":bot["context"]}),
        )?;
    }
    let db = &app.db;
    db.execute(
        "insert into model values('n4','analysis','fixture','fixture','claude',null)",
        [],
    )?;
    db.execute(
        "insert into session values('s',?,'general',1,null,'local','claude','n4',1)",
        [project],
    )?;
    for (i, n, cost) in [
        (1, None, None),
        (2, Some(0), Some(0)),
        (3, Some(17), None),
        (4, Some(300), Some(42)),
    ] {
        let key = format!("turn{i}");
        db.execute(
            "insert into turn values(?,?,'s',?,null,'completed',null)",
            params![key, project, i],
        )?;
        if i != 4 {
            db.execute("insert into analysis_run(id,project,task_id,question,status,created,revision) values(?,?,?,'合成','completed',1,1)",params![key,project,task.as_str()])?;
        }
        settings::snapshot(db, project, &key)?;
        db.execute(
            "insert into model_meter values(?,?,null,null,null,null,?,?)",
            params![key, i, n, cost],
        )?;
    }
    db.execute("update bot_role set state='ended'", [])?;
    settings::meter(db, "turn1", &V::Null)?;
    assert!(settings::meter(db, "turn1", &json!({"usdMicro":1})).is_err());
    let body = json!({"from":1,"until":4,"meter":true,"trace":"bot","target":"general"});
    let v = settings::read(db, project, &body)?;
    assert_eq!(v["projectUsage"]["calls"], 3);
    assert_eq!(v["projectUsage"]["known"], 2);
    assert_eq!(v["projectUsage"]["priced"], 1);
    assert_eq!(v["projectUsage"]["cost"], 0);
    assert_eq!(v["byTask"][0]["tokens"], 17);
    assert_eq!(v["bySession"][0]["calls"], 3);
    assert_eq!(v["byBot"].as_array().unwrap().len(), 2);
    assert!(
        v["byBot"]
            .as_array()
            .unwrap()
            .iter()
            .all(|b| b["calls"] == 3)
    );
    assert_eq!(v["turns"].as_array().unwrap().len(), 3);
    assert_eq!(v["turns"][1]["tokens"], 0);
    assert!(v["turns"][2]["tokens"].is_null());
    assert_eq!(settings::read(db, project, &body)?, v);
    let all = settings::read(
        db,
        project,
        &json!({"meter":true,"trace":"task","target":task}),
    )?;
    assert_eq!(all["projectUsage"]["tokens"], 317);
    assert_eq!(all["turns"].as_array().unwrap().len(), 3);
    for i in 5..=46 {
        let key = format!("page{i}");
        db.execute(
            "insert into turn values(?,?,'s',?,null,'completed',null)",
            params![key, project, i],
        )?;
        db.execute(
            "insert into model_meter(turn_id,observed,total) values(?,5,1)",
            [key],
        )?;
    }
    let first = settings::read(db, project, &json!({"trace":"session","target":"s"}))?;
    let edge = &first["turns"][39];
    db.execute(
        "insert into turn values('late',?,'s',47,null,'completed',null)",
        [project],
    )?;
    db.execute(
        "insert into model_meter(turn_id,observed,total) values('late',6,1)",
        [],
    )?;
    let rest = settings::read(
        db,
        project,
        &json!({"trace":"session","target":"s","before":edge["observed"],"last":edge["id"]}),
    )?;
    assert_eq!(rest["turns"].as_array().unwrap().len(), 6);
    assert!(
        rest["turns"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| !first["turns"].as_array().unwrap().contains(r))
    );
    db.execute(
        "update model set role='simulation' where binding_id='n4'",
        [],
    )?;
    assert_eq!(
        settings::read(db, project, &body)?["projectUsage"]["calls"],
        0
    );
    db.execute("update model set role='analysis' where binding_id='n4'", [])?;
    let other = call(
        &mut app,
        &json!("global"),
        "project",
        json!({"name":"账目"}),
    )?["id"]
        .clone();
    let empty = call(&mut app, &other, "settings", body)?;
    assert_eq!(empty["turns"], json!([]));
    assert_eq!(empty["projectUsage"]["calls"], 0);
    Ok(())
}

#[test]
fn n5_rewind() -> Result<()> {
    let tmp = Temp(test_dir().join(id()));
    fs::create_dir(&tmp.0)?;
    let mut app = App::open(tmp.0.clone())?;
    let p = call(
        &mut app,
        &json!("global"),
        "project",
        json!({"name":"历史"}),
    )?["id"]
        .clone();
    let project = p.as_str().unwrap();
    let a = call(&mut app, &p, "create", json!({"title":"旧原文"}))?["id"].clone();
    let b = call(&mut app, &p, "create", json!({"title":"下游","deps":[a]}))?["id"].clone();
    let read = |body: V| json!({"project":p,"cmd":"rewind","body":body});
    let before = app.call(&read(json!({})))?["events"][0]["key"].clone();
    let db = &app.db;
    db.execute(
        "insert into model values('n5','analysis','fixture','fixture','claude',null)",
        [],
    )?;
    db.execute(
        "insert into session values('s',?,'general',1,null,'local','claude','n5',1)",
        [project],
    )?;
    db.execute(
        "insert into turn values('m',?,'s',1,null,'completed',null)",
        [project],
    )?;
    db.execute("insert into analysis_run(id,project,task_id,question,status,created,revision) values('m',?,?,'旧原文','completed',1,1)",params![project,b.as_str()])?;
    db.execute(
        "insert into model_meter(turn_id,observed,total) values('m',1,17)",
        [],
    )?;
    for _ in 0..2 {
        board::emit_turn(
            db,
            project,
            "analysis",
            b.as_str().unwrap(),
            "旧原文",
            Some("m"),
        )?;
    }
    let after = app.call(&read(json!({})))?["events"][0]["key"].clone();
    call(
        &mut app,
        &p,
        "edit",
        json!({"id":b,"title":"新原文","deps":[],"rev":1}),
    )?;
    let tx = app.db.transaction()?;
    for i in 0..300 {
        board::command(
            &tx,
            project,
            "create",
            &json!({"title":format!("卡{i}")}),
            "fixture",
            0,
        )?;
    }
    tx.commit()?;
    drop(app);
    let mut app = App::open(tmp.0.clone())?;
    let page = app.call(&read(json!({})))?;
    assert_eq!(page["events"].as_array().unwrap().len(), 40);
    let changes = app.db.total_changes();
    assert!(page.get("rows").is_none());
    let next = app.call(&read(json!({"before":page["events"][39]["key"]})))?;
    assert_ne!(page["events"][39]["key"], next["events"][0]["key"]);
    let latest = &page["events"][0]["key"];
    let graph = app.call(&read(json!({"at":latest})))?;
    assert_eq!(graph["rows"].as_array().unwrap().len(), 256);
    assert_eq!(graph["more"], true);
    assert_eq!(graph["rows"][1]["deps"], json!([]));
    let rest = app.call(&read(
        json!({"at":latest,"after":graph["rows"][255]["number"]}),
    ))?;
    assert_eq!(rest["rows"].as_array().unwrap().len(), 46);
    assert_eq!(rest["more"], false);
    assert_eq!(rest["rows"][0]["number"], 257);
    assert_eq!(app.call(&read(json!({"until":1})))?["events"], json!([]));
    let old = app.call(&read(json!({"at":before})))?;
    assert_eq!(old["rows"].as_array().unwrap().len(), 2);
    assert_eq!(old["rows"][1]["deps"], json!([a]));
    assert!(old["rows"][1]["tokens"].is_null());
    let metered = app.call(&read(json!({"at":after})))?;
    assert_eq!(metered["rows"][1]["tokens"], 17);
    assert_eq!(metered["rows"][1]["session"], "s");
    assert!(!metered.to_string().contains("原文"));
    assert_eq!(changes, app.db.total_changes());
    let other = call(
        &mut app,
        &json!("global"),
        "project",
        json!({"name":"其他"}),
    )?;
    assert!(
        app.call(&json!({"project":other["id"],"cmd":"rewind","body":{"at":after}}))
            .is_err()
    );
    app.db.execute(
        "insert into board_grant(project,allowed) values(?1,0),(?1,1)",
        [project],
    )?;
    assert!(app.call(&read(json!({"at":after}))).is_err());
    assert_eq!(app.call(&read(json!({})))?["events"], json!([]));
    Ok(())
}

#[test]
fn e3_dispatch_without_proof() -> Result<()> {
    let tmp = Temp(test_dir().join(format!("e0-e3-{}", id())));
    fs::create_dir(&tmp.0)?;
    let mut app = App::open(tmp.0.clone())?;
    for provider in ["codex", "claude"] {
        let (p, target, sent) = managed_fixture(&mut app, provider)?;
        assert!(sent.get("intent").is_none(), "缺证仍签发发送意图");
        assert_eq!(sent["blocked"], true);
        assert_eq!(sent["provider"], provider);
        assert!(field(&sent, "reason", 500)?.contains("订阅"));
        let request = json!({"project":p,"cmd":"dispatchMessage","body":target,"request":id()});
        let blocked = app.call(&request)?;
        drop(app);
        app = App::open(tmp.0.clone())?;
        assert_eq!(app.call(&request)?, blocked);
        let original: String = app.db.query_row(
            "select request_id from message where message_id=?",
            [field(&target, "id", 64)?],
            |r| r.get(0),
        )?;
        let receipt = call(
            &mut app,
            &p,
            "messageReceipt",
            json!({"session":target["session"],"request":original}),
        )?;
        assert_eq!(receipt["preflight"], blocked);
        assert_eq!(receipt["intent"], V::Null);
        assert_eq!(receipt["tools"], 0);
        assert_eq!(
            app.db.query_row(
                "select delivery_state from message where message_id=?",
                [field(&target, "id", 64)?],
                |r| r.get::<_, String>(0)
            )?,
            "queued"
        );
        assert!(
            !app.db
                .prepare("select 1 from intent where target=?")?
                .exists([field(&target, "id", 64)?])?
        );
    }
    Ok(())
}

#[test]
fn e3_analysis_and_managed_guards() -> Result<()> {
    let tmp = Temp(test_dir().join(format!("e0-e3-{}", id())));
    fs::create_dir(&tmp.0)?;
    let mut app = App::open(tmp.0.clone())?;
    let p = call(
        &mut app,
        &json!("global"),
        "project",
        json!({"name":"离线"}),
    )?["id"]
        .clone();
    let t = call(&mut app, &p, "create", json!({"title":"合成任务"}))?["id"].clone();
    for provider in ["codex", "claude"] {
        let mut v = json!({"project":p,"cmd":"ask","request":id(),"preview":app.owner,
            "body":{"id":t,"rev":1,"provider":provider,"model":"fixture","question":"合成输入","subscription":true,"paidFallback":false}});
        v["ticket"] = app.call(&v)?["ticket"].clone();
        v.as_object_mut().unwrap().remove("preview");
        let entry = app.call(&v)?;
        app.pump()?;
        let key = field(&entry, "id", 64)?;
        assert_eq!(
            app.db.query_row(
                "select delivery_state from message where message_id=?",
                [key],
                |r| r.get::<_, String>(0)
            )?,
            "cancelled"
        );
        assert!(
            app.db
                .prepare("select 1 from activity where project=? and summary like ?")?
                .exists(params![p.as_str(), format!("E3 {provider} 未发送%订阅%")])?
        );
        let snapshot = call(&mut app, &p, "read", json!({}))?;
        assert!(snapshot["feed"].as_array().unwrap().iter().any(|row| {
            row["text"]
                .as_str()
                .is_some_and(|s| s.contains(&format!("E3 {provider} 未发送")))
        }));
        let turn = ManagedTurn {
            root: &tmp.0,
            native: false,
            resume: None,
            project: p.as_str().unwrap(),
            session: key,
            message: key,
            revision: 1,
            intent: key,
            provider,
            model: "fixture",
            attempt: key,
            writer: key,
            control: 1,
            expires: now() + 10000,
            authorize: &|_, _| panic!("缺证不得进入写入授权"),
        };
        assert!(turn.run(&app.db).unwrap_err().to_string().contains("订阅"));
        for mode in [provider::Mode::Analysis, provider::Mode::Layout] {
            let dir = tmp.0.join(id());
            assert!(
                analysis::spawn((&app.db, key), &dir, provider, "fixture", mode, || panic!(
                    "不应启动"
                ))
                .err()
                .unwrap()
                .to_string()
                .contains("禁止启动")
            );
            assert!(!dir.exists());
        }
    }
    Ok(())
}
