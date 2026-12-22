use super::*;

// 双通道只装载测试目录中的坐标文件。没有向桌面暴露写入效果或伪造构建的入口。
fn revisit(app: &mut App, j: &Job, active: &Path) -> Result<bool> {
    let bytes = fs::read_to_string(active)?;
    let layout: V = serde_json::from_str(&bytes)?;
    let tx = app.db.transaction()?;
    let tested: String = tx.query_row(
        "select json_extract(o.result,'$.fixed') from current_delivery d
         join operation o on o.attempt_id=d.delivery_id join workspace w using(attempt_id)
         where d.project_id=? and d.task_id=? and d.delivery_id=? and o.candidate=?
         and d.actual_ref=? and w.state='released'",
        params![j.p, j.t, j.a, j.c, j.head],
        |r| r.get(0),
    )?;
    if hash(&bytes) != j.head
        || layout != serde_json::from_str::<V>(&tested)?
        || workspace::overlap(&bytes)?
    {
        return Ok(false);
    }
    let build = hash(format!("{}:{}", app.build, hash(&bytes)));
    tx.execute(
        "insert into build values(?1,'fixture',?2,?3,'trial','3') on conflict(build_id) do nothing",
        params![build, hash(&bytes), app.build],
    )?;
    if tx.execute("insert into signal values('layout:'||?1,?2,?3,null,?4,'fixture-layout-pass') on conflict(signal_id) do nothing",
        params![j.a,j.p,build,now()])? == 1 {
        let text = format!("隔离布局回看通过 · 构建 {build} · 交付 {} · 下次切换后复查遮挡",j.a);
        board::emit(&tx,&j.p,"verified",&j.t,&text)?;
        let mut q = tx.prepare("select proposal_id from proposal join finding using(project_id,finding_id) where project_id=? and finding.task_id=? and consumed_at is not null")?;
        for key in q.query_map(params![j.p,j.t],|r|r.get::<_,String>(0))? {
            board::emit(&tx,&j.p,"verified",&key?,&text)?;
        }
    }
    tx.commit()?;
    Ok(true)
}

#[test]
fn j1_manual_then_bot() -> Result<()> {
    let root = Temp(env::temp_dir().join(format!("rota-j1-{}", id())));
    fs::create_dir(&root.0)?;
    let open = || App::open(root.0.clone());
    let mut app = open()?;
    for bot in [false, true] {
        let project = call(
            &mut app,
            "global",
            "project",
            json!({"name":if bot {"目标巡视"} else {"人工建卡"}}),
        )?;
        let p = project["id"].as_str().unwrap();
        let mut proposal = V::Null;
        let task = if bot {
            call(&mut app, p, "bot", json!({"enabled":true}))?;
            call(
                &mut app,
                p,
                "goal",
                json!({"text":"消除连线遮挡","layout":true,"bot":"general"}),
            )?;
            let tx = app.db.transaction()?;
            research::observe(&tx, now())?;
            tx.commit()?;
            let view = call(&mut app, p, "read", json!({}))?;
            proposal = view["proposals"][0]["id"].clone();
            let t =
                call(&mut app, p, "adopt", json!({"id":proposal,"exercise":true}))?["id"].clone();
            call(&mut app, p, "ready", json!({"id":t,"rev":1}))?;
            assert_eq!(
                count(
                    &app.db,
                    "select count(*) from proposal q join goal g on g.project_id=q.project_id and g.goal_id=q.goal_id and g.revision=q.goal_rev join finding f using(project_id,finding_id) where q.consumed_at is not null and f.status='linked'"
                ),
                1
            );
            t
        } else {
            assert_eq!(call(&mut app, p, "read", json!({}))?["bot"], false);
            ready(&mut app, p, json!([]))?
        };
        let follower = ready(&mut app, p, json!([task]))?;
        assert!(!control(&app.db, p)?.1);
        assert!(jobs(&app.db)?.is_empty());
        assert!(call(&mut app, p, "run", json!({"id":follower})).is_err());
        call(&mut app, p, "run", json!({"id":task}))?;
        let original: V = serde_json::from_str(workspace::BEFORE)?;
        let fixed: V = serde_json::from_str(workspace::AFTER)?;
        let receipt = json!({"base":"base","head":hash(workspace::AFTER),"files":1,"verdict":"pass",
            "before":workspace::overlap(workspace::BEFORE)?,"after":workspace::overlap(workspace::AFTER)?,"original":original,"fixed":fixed});
        for stage in ["prepare", "review", "test"] {
            let job = jobs(&app.db)?.remove(0);
            assert_eq!(job.stage, stage);
            apply(&app.db, &job, &receipt, &app.build)?;
        }
        let j = jobs(&app.db)?.remove(0);
        assert_eq!(j.stage, "merge");
        // 模拟合入已落盘、登记事务未提交即断电。重开库后注入已核对的主线回执。
        let merged = root.0.join(&j.a);
        fs::write(&merged, workspace::AFTER)?;
        let build = app.build.clone();
        let tx = app.db.transaction()?;
        apply(&tx, &j, &receipt, &build)?;
        tx.rollback()?;
        drop(app);
        {
            let (mut db, _, _, _) = storage::open(&root.0)?;
            assert_eq!(evidence(&db, p, &j.t)?[0]["delivery"], V::Null);
            let recovered = json!({"head":hash(fs::read(&merged)?),"recovered":true});
            for _ in 0..2 {
                let tx = db.transaction()?;
                apply(&tx, &j, &recovered, &build)?;
                tx.commit()?;
            }
        }
        app = open()?;
        assert!(matches!(open(),Err(e) if e.to_string().contains("实例已在使用")));
        assert!(app.epoch > j.boot);
        let changes = app.db.total_changes();
        apply(&app.db, &j, &receipt, &app.build)?;
        assert_eq!(app.db.total_changes(), changes);
        let body = json!({"id":task,"attempt":j.a});
        f1_confirm(&mut app, p, "retryCleanup", body)?;
        let cleanup = jobs(&app.db)?.remove(0);
        assert_eq!(cleanup.stage, "cleanup");
        let stable = root.0.join("stable");
        let trial = root.0.join("trial");
        fs::write(&stable, workspace::BEFORE)?;
        fs::copy(&merged, &trial)?;
        fs::remove_file(&merged)?;
        apply(&app.db, &cleanup, &receipt, &app.build)?;
        let audit = call(&mut app, p, "evidence", json!({"id":task}))?;
        assert_eq!(audit[0]["released"], 1);
        assert_eq!(audit[0]["delivery"], j.a);
        assert_eq!(audit[0]["candidate"], j.c);
        assert_eq!(audit[0]["review"], "pass");
        assert_eq!(audit[0]["tested"], "pass");
        assert_eq!(audit[0]["merged"], j.head);
        assert_eq!(audit[0]["effect"], "生效版本效果待验证");
        let active = root.0.join("active");
        fs::copy(&stable, &active)?;
        assert!(!revisit(&mut app, &j, &active)?);
        // 无遮挡但并非本次测试过的资源，也不能回写通过。
        fs::write(&active, workspace::AFTER.replace("90", "91"))?;
        assert!(!revisit(&mut app, &j, &active)?);
        fs::copy(&trial, &active)?;
        drop(app);
        app = open()?;
        assert_eq!(call(&mut app, p, "evidence", json!({"id":task}))?, audit);
        for _ in 0..2 {
            assert!(revisit(&mut app, &j, &active)?);
        }
        let before = call(&mut app, p, "evidence", json!({"id":task}))?;
        assert!(
            before[0]["effect"]
                .as_str()
                .unwrap()
                .starts_with("隔离布局回看通过")
        );
        if bot {
            // 通过模拟本人讨论记录回看结论，走现有整理、核实和撤回入口。
            let note = format!("交付 {} 纠正连线位置后，隔离构建回看未遮挡", j.a);
            call(&mut app, p, "note", json!({"text":note}))?;
            call(&mut app, p, "maintenance", json!({"op":"start"}))?;
            experience::tick(&app.db)?;
            let lessons = |app: &mut App| call(app, p, "memorySearch", json!({"kind":"lesson"}));
            let item = lessons(&mut app)?["local"][0].clone();
            assert_eq!(item["text"], note);
            let change = |op: &str| json!({"id":item["id"],"head":item["head"],"op":op});
            f1_confirm(&mut app, p, "lesson", change("verify"))?;
            assert!(!lessons(&mut app)?["local"][0]["verified"].is_null());
            fs::copy(&stable, &active)?;
            assert!(workspace::overlap(&fs::read_to_string(&active)?)?);
            let body = json!({"id":task,"proposal":proposal,"delivery":j.a,"version":hash(fs::read(&active)?)});
            for _ in 0..2 {
                call(&mut app, p, "recurrence", body.clone())?;
            }
            f1_confirm(&mut app, p, "lesson", change("withdraw"))?;
            assert_eq!(lessons(&mut app)?["local"], json!([]));
            let correction = format!("交付 {} 切回旧布局后复发，纠正为每次切换均需重验", j.a);
            call(&mut app, p, "note", json!({"text":correction}))?;
            experience::tick(&app.db)?;
            let revised = lessons(&mut app)?["local"][0].clone();
            assert_eq!(revised["text"], correction);
            assert!(revised["verified"].is_null());
            assert_eq!(
                count(
                    &app.db,
                    "select count(*) from finding where status='recurrent'"
                ),
                1
            );
        }
        drop(app);
        app = open()?;
        assert_eq!(call(&mut app, p, "evidence", json!({"id":task}))?, before);
        let totals = app.db.query_row(
            "select (select count(*) from delivery where project_id=?1),
                    (select count(*) from attempt where project_id=?1),
                    (select count(*) from task where project_id=?1)",
            [p],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                ))
            },
        )?;
        assert_eq!(totals, (1, 1, 2));
        let view = call(&mut app, p, "read", json!({}))?;
        for target in [Some(&task), bot.then_some(&proposal)]
            .into_iter()
            .flatten()
        {
            assert_eq!(
                view["feed"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|event| event["target"] == *target
                        && event["type"] == "verified"
                        && event["text"].as_str().is_some_and(
                            |text| text.contains(&j.a) && text.contains("下次切换后复查遮挡")
                        ))
                    .count(),
                1
            );
        }
        let card = view["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["id"] == task)
            .unwrap();
        assert_eq!(card["delivery"], j.a);
        if bot {
            assert_eq!(card["discoveries"][0]["id"], proposal);
            assert_eq!(card["discoveries"][0]["botId"], "general");
            assert_eq!(
                card["discoveries"][0]["recurrences"]
                    .as_array()
                    .unwrap()
                    .len(),
                1
            );
        } else {
            assert_eq!(card["discoveries"], json!([]));
        }
        assert_eq!(
            count(&app.db, "select count(*) from control where pilot_enabled"),
            0
        );
        assert!(jobs(&app.db)?.is_empty());
        simulate(&mut app, p, &follower)?;
    }
    Ok(())
}
