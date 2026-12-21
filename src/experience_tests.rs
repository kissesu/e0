#[test]
fn lesson_recovery() -> Result<()> {
    let root = Temp(env::temp_dir().join(format!("rota-lesson-{}", id())));
    fs::create_dir(&root.0)?;
    let open = || App::open(root.0.clone());
    let mut app = open()?;
    let project = |name: &str| json!({"project":"global","cmd":"project","body":{"name":name},"request":id()});
    let p = app.call(&project("甲"))?["id"].clone();
    let q = app.call(&project("乙"))?["id"].clone();
    let cmd = |cmd: &str, body: V| json!({"project":p,"cmd":cmd,"body":body,"request":id()});
    app.call(&cmd("bot", json!({"enabled":true})))?;
    let domain =
        app.call(&cmd("domain", json!({"name":"设计","purpose":"设计核对"})))?["id"].clone();
    let second =
        app.call(&cmd("domain", json!({"name":"验证","purpose":"验证返工"})))?["id"].clone();
    let list = cmd("memorySearch", json!({"kind":"lesson"}));
    let mut other = list.clone();
    other["project"] = q.clone();
    let empty = app.call(&other)?;
    let maintain = |op: &str| cmd("maintenance", json!({"op":op}));
    app.call(&cmd("note", json!({"text":"甲私有失败记录"})))?;
    assert_eq!(app.call(&list)?["behind"], true);
    app.call(&maintain("start"))?;
    drop(app);
    let file = root.0.join("business.db");
    let before = fs::read(&file)?;
    let mut app = open()?;
    assert_eq!(app.call(&list)?["behind"], false);
    experience::tick(&app.db)?;
    let changes = app.db.total_changes();
    experience::tick(&app.db)?;
    assert_eq!(changes, app.db.total_changes());
    let candidate = app.call(&list)?["local"][0].clone();
    assert_eq!(candidate["text"], "甲私有失败记录");
    assert_eq!(app.call(&other)?, empty);
    let change = |item: &V, op: &str, target: V| {
        cmd(
            "lesson",
            json!({"id":item["id"],"head":item["head"],"op":op,"target":target}),
        )
    };
    let preview = |mut v: V, app: &mut App| {
        v["preview"] = json!(app.owner);
        app.call(&v)
    };
    assert!(preview(change(&candidate, "share", q.clone()), &mut app).is_err());
    let verify = change(&candidate, "verify", V::Null);
    let mut forged = verify.clone();
    forged["project"] = q.clone();
    assert!(preview(forged, &mut app).is_err());
    confirmed(&mut app, verify)?;
    let split = change(&candidate, "move", domain.clone());
    preview(split.clone(), &mut app)?;
    assert_eq!(app.call(&list)?["local"][0]["domain"], "general");
    confirmed(&mut app, split)?;
    drop(app);
    let mut app = open()?;
    let design = app.call(&list)?["local"][0].clone();
    assert_eq!(design["domain"], domain);
    assert!(preview(change(&candidate, "move", second.clone()), &mut app).is_err());
    confirmed(&mut app, change(&design, "move", json!("general")))?;
    let merged = app.call(&list)?["local"][0].clone();
    assert_eq!(merged["domain"], "general");
    confirmed(&mut app, change(&merged, "share", q.clone()))?;
    let shared = app.call(&other)?;
    assert!(shared["shared"].is_string());
    assert_eq!(shared["local"], json!([]));
    for private in [&p, &candidate["text"], &candidate["id"]] {
        assert!(!shared.to_string().contains(private.as_str().unwrap()));
    }
    let export = app.call(&list)?["local"][0]["exports"][0]["id"].clone();
    drop(app);
    let snapshot = fs::read(&file)?;
    let mut app = open()?;
    confirmed(&mut app, change(&merged, "unshare", export))?;
    confirmed(&mut app, change(&merged, "undo", V::Null))?;
    drop(app);
    fs::write(&file, snapshot)?;
    let mut app = open()?;
    assert_eq!(app.call(&other)?, empty);
    assert_eq!(app.call(&list)?["local"][0]["domain"], domain);
    confirmed(&mut app, change(&design, "share", q.clone()))?;
    app.db.execute(
        "insert into board_grant(project,allowed) values(?,0),(?,1)",
        params![q.as_str(), q.as_str()],
    )?;
    assert_eq!(app.call(&other)?, empty);
    app.call(&maintain("stop"))?;
    drop(app);
    let bound = fs::read(&file)?;
    let mut app = open()?;
    for enabled in [false, true] {
        app.call(&cmd("bot", json!({"id":domain,"enabled":enabled})))?;
    }
    assert!(app.call(&list)?["local"][0]["domain"].is_null());
    assert!(preview(change(&design, "move", json!("general")), &mut app).is_err());
    drop(app);
    fs::write(&file, bound)?;
    let mut app = open()?;
    assert!(app.call(&list)?["local"][0]["domain"].is_null());
    confirmed(&mut app, change(&design, "withdraw", V::Null))?;
    drop(app);
    fs::write(&file, before)?;
    let mut app = open()?;
    assert_eq!(app.call(&list)?["scheduled"], false);
    app.call(&maintain("organize"))?;
    assert_eq!(app.call(&list)?["local"], json!([]));
    app.call(&cmd("note", json!({"text":"纠正后的返工"})))?;
    app.call(&maintain("organize"))?;
    let item = app.call(&list)?["local"][0].clone();
    confirmed(&mut app, change(&item, "verify", V::Null))?;
    confirmed(&mut app, change(&item, "share", q.clone()))?;
    drop(app);
    let snapshot = fs::read(&file)?;
    let mut app = open()?;
    confirmed(
        &mut app,
        cmd("forget", json!({"kind":"note","id":item["source"]})),
    )?;
    drop(app);
    fs::write(&file, snapshot)?;
    let mut app = open()?;
    app.call(&maintain("rebuild"))?;
    experience::tick(&app.db)?;
    assert_eq!(app.call(&list)?["local"], json!([]));
    assert_eq!(app.call(&other)?, empty);
    assert!(preview(change(&item, "move", second.clone()), &mut app).is_err());
    Ok(())
}

#[test]
fn lesson_interrupted_mapping() -> Result<()> {
    let root = Temp(env::temp_dir().join(format!("rota-split-{}", id())));
    fs::create_dir(&root.0)?;
    let open = || App::open(root.0.clone());
    let mut app = open()?;
    let p = app
        .call(&json!({"project":"global","cmd":"project","body":{"name":"拆合"},"request":id()}))?
        ["id"]
        .clone();
    let cmd = |cmd: &str, body: V| json!({"project":p,"cmd":cmd,"body":body,"request":id()});
    app.call(&cmd("bot", json!({"enabled":true})))?;
    let mut domains = vec![];
    for name in ["设计", "验证"] {
        domains.push(app.call(&cmd("domain", json!({"name":name,"purpose":name})))?["id"].clone());
        app.call(&cmd("note", json!({"text":format!("{name}失败")})))?;
    }
    app.call(&cmd("maintenance", json!({"op":"organize"})))?;
    let list = cmd("memorySearch", json!({"kind":"lesson"}));
    let items = app.call(&list)?["local"].clone();
    let change = |item: &V, op: &str, target: &V| {
        cmd(
            "lesson",
            json!({"id":item["id"],"head":item["head"],"op":op,"target":target}),
        )
    };
    for item in items.as_array().unwrap() {
        confirmed(&mut app, change(item, "verify", &V::Null))?;
    }
    confirmed(&mut app, change(&items[0], "move", &domains[0]))?;
    app.db.execute_batch("create temp trigger interrupt_move after insert on lesson_move begin select raise(abort,'模拟中断'); end;")?;
    let retry = change(&items[1], "move", &domains[1]);
    assert!(
        confirmed(&mut app, retry.clone())
            .unwrap_err()
            .to_string()
            .contains("模拟中断")
    );
    drop(app);
    let mut app = open()?;
    let partial = app.call(&list)?;
    assert_eq!(partial["local"][0]["domain"], domains[0]);
    assert_eq!(partial["local"][1]["domain"], "general");
    confirmed(&mut app, retry)?;
    let both = app.call(&list)?;
    for (i, domain) in domains.iter().enumerate() {
        let item = &both["local"][i];
        assert_eq!(item["domain"], *domain);
        confirmed(&mut app, change(item, "move", &json!("general")))?;
    }
    assert!(
        app.call(&list)?["local"]
            .as_array()
            .unwrap()
            .iter()
            .all(|v| v["domain"] == "general")
    );
    assert_eq!(
        app.db
            .query_row("select count(*) from lesson_move", [], |r| r
                .get::<_, i64>(0))?,
        4
    );
    Ok(())
}
