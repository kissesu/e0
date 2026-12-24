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
// 登记一次已领取的交接。供应商事件由各用例写入，不启动执行进程。
struct Round {
    project: String,
    task: String,
    attempt: String,
    handoff: session::Handoff,
}
impl Round {
    fn event(&self, kind: &str) -> V {
        json!({"session":self.handoff.session,"id":self.handoff.message,"intent":self.handoff.intent,"revision":1,"kind":kind,"turn":"本轮","model":"fixture"})
    }
    fn state(&self, db: &Db) -> Result<String> {
        Ok(db.query_row(
            "select delivery_state from message where message_id=?",
            [&self.handoff.message],
            |r| r.get(0),
        )?)
    }
    fn record(&self, db: &Db, e: &V) -> Result<V> {
        let state = self.state(db)?;
        session::event(db, &self.task, "fixture", &self.handoff.message, &state, e)
    }
    fn prompt(&self, app: &App) -> Result<String> {
        session::prompt(
            &app.db,
            &app.root,
            &self.project,
            &self.handoff.session,
            &self.handoff.message,
            1,
        )
    }
}
fn managed(app: &mut App, p: &V, t: &V, provider: &str) -> Result<Round> {
    let (project, task) = (p.as_str().unwrap(), t.as_str().unwrap());
    let attempt = id();
    app.db.execute(
        "insert into attempt values(?1,?2,?3,1,?4,1,'unassigned',null,'running','manual')",
        params![attempt, project, task, board::control(&app.db, project)?.0],
    )?;
    app.db.execute(
        "insert into operation values(?,?,?,null,'executing',null,0)",
        params![attempt, project, task],
    )?;
    board::state(&app.db, project, task, "executing", "交接中")?;
    resumed(
        app,
        Round {
            project: project.to_owned(),
            task: task.to_owned(),
            attempt,
            handoff: session::Handoff {
                session: String::new(),
                message: String::new(),
                intent: String::new(),
            },
        },
        provider,
    )
}
// 同一尝试再执行一次会新开会话。
fn resumed(app: &mut App, mut round: Round, provider: &str) -> Result<Round> {
    let db = &app.db;
    let receipt: String = db.query_row(
        "select receipt_id from request where scope=? order by rowid desc limit 1",
        [&round.project],
        |r| r.get(0),
    )?;
    round.handoff = session::open(
        db,
        &app.root,
        (&round.project, &round.task, 1),
        &round.attempt,
        (provider, "fixture"),
        "修改说明文件",
        (&receipt, &id()),
    )?;
    db.execute(
        "update attempt set binding_id=? where attempt_id=?",
        params![round.handoff.session, round.attempt],
    )?;
    db.execute(
        "update intent set action='sendManaged' where intent_id=?",
        [&round.handoff.intent],
    )?;
    Ok(round)
}
fn card(app: &mut App) -> Result<(V, V)> {
    let p = call(app, &json!("global"), "project", json!({"name":"会话"}))?["id"].clone();
    let t = call(app, &p, "create", json!({"title":"修改说明文件"}))?["id"].clone();
    call(app, &p, "ready", json!({"id":t,"rev":1}))?;
    Ok((p, t))
}

#[test]
fn handoff_facts_survive_restart() -> Result<()> {
    let tmp = Temp(test_dir().join(id()));
    fs::create_dir(&tmp.0)?;
    let mut app = App::open(tmp.0.clone())?;
    let (p, t) = card(&mut app)?;
    let round = managed(&mut app, &p, &t, "codex")?;
    assert_eq!(round.prompt(&app)?, "修改说明文件");
    // 正文文件被改写后不能再交给供应商。
    let part: String = app
        .db
        .query_row("select blob_id from message_part", [], |r| r.get(0))?;
    let file = tmp.0.join(format!("part-{part}"));
    fs::write(&file, "改写说明文件")?;
    assert!(round.prompt(&app).is_err());
    fs::write(&file, "修改说明文件")?;
    assert_eq!(round.prompt(&app)?, "修改说明文件");
    let mut stale = round.event("accepted");
    stale["intent"] = json!("旧交接");
    assert!(round.record(&app.db, &stale).is_err());

    // 已领取但没有回执时重启，只能核对，不能当作未发送。
    drop(app);
    let mut app = App::open(tmp.0.clone())?;
    assert_eq!(round.state(&app.db)?, "unknown");
    assert!(round.record(&app.db, &round.event("blocked")).is_err());
    let mut wrong = round.event("accepted");
    wrong["model"] = json!("其他模型");
    assert!(round.record(&app.db, &wrong).is_err());
    round.record(&app.db, &round.event("accepted"))?;
    let cursor = call(&mut app, &p, "read", json!({}))?["cursor"].clone();
    let mut e = round.event("delta");
    e["seq"] = json!(2);
    e["text"] = json!("分片");
    assert!(round.record(&app.db, &e).is_err());
    for seq in 1..=22 {
        e["seq"] = json!(seq);
        round.record(&app.db, &e)?;
    }
    assert_eq!(round.record(&app.db, &e)?["duplicate"], true);
    e["text"] = json!("改动");
    assert!(round.record(&app.db, &e).is_err());
    let mut tool = round.event("tool");
    tool["tool"] = json!("检查");
    for i in 0..10 {
        tool["call"] = json!(i.to_string());
        for state in ["started", "completed"] {
            tool["state"] = json!(state);
            tool["output"] = json!(format!("记录{i}"));
            assert_eq!(round.record(&app.db, &tool)?["duplicate"], false);
            assert_eq!(round.record(&app.db, &tool)?["duplicate"], true);
        }
    }
    let feed = call(&mut app, &p, "read", json!({"after":cursor}))?;
    assert_eq!(feed["partial"], true);
    assert_eq!(feed["feed"].as_array().unwrap().len(), 42);

    drop(app);
    let mut app = App::open(tmp.0.clone())?;
    let read = |app: &mut App, after: i64| {
        let body =
            json!({"session":round.handoff.session,"id":round.handoff.message,"after":after});
        call(app, &p, "turnEvents", body)
    };
    let first = read(&mut app, 0)?;
    assert_eq!(first.as_array().unwrap().len(), 40);
    assert_eq!(first[0]["event"]["kind"], "accepted");
    let rest = read(&mut app, 40)?;
    assert_eq!(rest.as_array().unwrap().len(), 3);
    assert!(rest[1]["ref"].is_string());
    assert_ne!(rest[1]["ref"], rest[2]["ref"]);
    assert_eq!(rest[2]["event"]["output"], "记录9");
    assert_eq!(
        app.db
            .query_row("select state from turn", [], |r| r.get::<_, String>(0))?,
        "reconciling"
    );
    app.db.execute(
        "insert into board_grant(project,allowed) values(?,0)",
        [p.as_str()],
    )?;
    assert!(read(&mut app, 0).is_err());
    Ok(())
}

#[test]
fn unfinished_tool_blocks_final() -> Result<()> {
    let tmp = Temp(test_dir().join(id()));
    fs::create_dir(&tmp.0)?;
    let mut app = App::open(tmp.0.clone())?;
    let (p, t) = card(&mut app)?;
    let round = managed(&mut app, &p, &t, "codex")?;
    round.record(&app.db, &round.event("accepted"))?;
    let mut e = round.event("tool");
    e["call"] = json!("c");
    e["tool"] = json!("检查");
    e["state"] = json!("completed");
    assert!(round.record(&app.db, &e).is_err());
    e["state"] = json!("started");
    round.record(&app.db, &e)?;
    let mut last = round.event("final");
    last["text"] = json!("终稿");
    assert!(round.record(&app.db, &last).is_err());
    e["state"] = json!("failed");
    round.record(&app.db, &e)?;
    round.record(&app.db, &last)?;
    assert_eq!(round.state(&app.db)?, "completed");
    assert!(round.record(&app.db, &round.event("stopped")).is_err());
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

#[test]
fn mesh_attribution_survives_replay() -> Result<()> {
    let tmp = Temp(test_dir().join(id()));
    fs::create_dir(&tmp.0)?;
    let mut app = App::open(tmp.0.clone())?;
    let (p, t) = card(&mut app)?;
    let project = p.as_str().unwrap();
    let first = board::snapshot(&app.db, project, &json!({}))?;
    assert!(first["feed"][0]["source"].is_null());
    let round = managed(&mut app, &p, &t, "codex")?;
    let (session, message) = (round.handoff.session.clone(), round.handoff.message.clone());
    let round = resumed(&mut app, round, "claude")?;
    let expected = [
        (session, message),
        (round.handoff.session, round.handoff.message),
    ];
    let check = |app: &App, state: &str| -> Result<()> {
        let v = board::snapshot(&app.db, project, &json!({"after":first["cursor"]}))?;
        for (session, message) in &expected {
            let e = v["feed"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e["source"]["turn"] == *message)
                .expect("缺少来源");
            assert_eq!(e["target"], t);
            assert_eq!(e["source"]["session"], *session);
            assert_eq!(e["source"]["state"], state);
        }
        Ok(())
    };
    check(&app, "sending")?;
    drop(app);
    let app = App::open(tmp.0.clone())?;
    check(&app, "unknown")
}

#[test]
fn w3_worker_commit_visible_before_notification() -> Result<()> {
    let tmp = Temp(test_dir().join(id()));
    fs::create_dir(&tmp.0)?;
    let mut app = App::open(tmp.0.clone())?;
    let (p, t) = card(&mut app)?;
    let project = p.as_str().unwrap();
    let round = managed(&mut app, &p, &t, "codex")?;
    let session = &round.handoff.session;
    let message = &round.handoff.message;
    let writer = Db::open(tmp.0.join("business.db"))?;
    storage::configure(&writer)?;
    let mut e = round.event("accepted");
    let old = version(&app.db)?;
    let tx = writer.unchecked_transaction()?;
    round.record(&tx, &e)?;
    assert_eq!(old, version(&app.db)?);
    assert_eq!(session::events(&app.db, project, &e)?, json!([]));
    tx.commit()?;
    assert_ne!(old, version(&app.db)?);
    let view = call(&mut app, &p, "read", json!({}))?;
    let task = &view["tasks"][0];
    assert_eq!(task["managed"]["id"], *message, "{task}");
    assert_eq!(task["detail"], "受管执行 · fixture 已接收");
    assert_eq!(task["executor"]["session"], *session);
    assert_eq!(task["executor"]["provider"], "codex");
    // 回执只由写者登记，窗口没有提交入口。
    assert!(call(&mut app, &p, "sessionEvent", e.clone()).is_err());
    let cursor = view["cursor"].clone();
    e = round.event("delta");
    e["seq"] = json!(1);
    e["text"] = json!("正文");
    e["turn"] = json!("旧轮");
    let tx = writer.unchecked_transaction()?;
    assert!(round.record(&tx, &e).is_err());
    e["turn"] = json!("本轮");
    round.record(&tx, &e)?;
    tx.commit()?;
    let view = call(&mut app, &p, "read", json!({"after":cursor}))?;
    assert_eq!(view["partial"], true);
    let event = &view["feed"][0];
    assert_eq!(event["text"], "受管执行 · 正文");
    assert_eq!(event["source"]["session"], *session);
    assert_eq!(event["source"]["turn"], *message);
    assert_eq!(event["source"]["attempt"], round.attempt);
    assert_eq!(event["source"]["provider"], "codex");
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
