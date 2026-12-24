use super::*;

#[test]
fn j1_manual_then_bot() -> Result<()> {
    let root = Temp(test_dir().join(format!("e0-j1-{}", id())));
    fs::create_dir(&root.0)?;
    let open = || App::open(root.0.clone());
    let mut app = open()?;
    for bot in [false, true] {
        let repo = repository()?;
        let project = call(
            &mut app,
            "global",
            "project",
            json!({"name":if bot {"目标巡视"} else {"人工建卡"}}),
        )?;
        let p = field(&project, "id", 64)?;
        confirm(&mut app, p, "bindRepository", json!({"path":repo.0}))?;
        let mut proposal = V::Null;
        let task = if bot {
            call(&mut app, p, "bot", json!({"enabled":true}))?;
            call(
                &mut app,
                p,
                "goal",
                json!({"text":"补充操作说明","bot":"general"}),
            )?;
            let tx = app.db.transaction()?;
            research::observe(&tx, now())?;
            tx.commit()?;
            let view = call(&mut app, p, "read", json!({}))?;
            proposal = view["proposals"][0]["id"].clone();
            let t = call(&mut app, p, "adopt", json!({"id":proposal}))?["id"].clone();
            let edit = json!({"id":t,"rev":1,"title":"补充操作说明","scope":"task.txt"});
            call(&mut app, p, "edit", edit)?;
            call(&mut app, p, "ready", json!({"id":t,"rev":2}))?;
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
        assert!(prepare(&mut app, p, &follower).is_err());
        prepare(&mut app, p, &task)?;
        real_merge(&mut app)?;
        let j = dispatch(&app)?;
        assert_eq!(j.stage, "merge");
        // 合入已落盘，登记事务未提交即断电。重开后由完成凭证补登记，只登记一次。
        let result = workspace::run(&app.root, &j, false)?;
        let build = app.build.clone();
        let tx = app.db.transaction()?;
        finish(&tx, &j, Ok(result.clone()), &build)?;
        tx.rollback()?;
        assert_eq!(evidence(&app.db, p, &j.t)?[0]["delivery"], V::Null);
        drop(app);
        app = open()?;
        assert!(matches!(open(),Err(e) if e.to_string().contains("实例已在使用")));
        assert!(app.epoch > j.boot);
        let changes = app.db.total_changes();
        app.recover_jobs()?;
        let held = evidence(&app.db, p, &j.t)?;
        assert_eq!(held[0]["delivery"], j.a);
        finish(&app.db, &j, Ok(result), &build)?;
        assert_eq!(evidence(&app.db, p, &j.t)?, held);
        assert!(app.db.total_changes() > changes);
        assert_eq!(held[0]["stage"], "held");
        assert_eq!(held[0]["released"], 0);
        let body = json!({"id":task,"attempt":j.a});
        confirm(&mut app, p, "retryCleanup", body)?;
        execute(&mut app, "cleanup")?;
        assert!(!root.0.join(&j.a).join("worker").exists());
        let audit = call(&mut app, p, "evidence", json!({"id":task}))?;
        assert_eq!(audit[0]["released"], 1);
        assert_eq!(audit[0]["delivery"], j.a);
        assert_eq!(audit[0]["candidate"], j.c);
        assert_eq!(audit[0]["review"], "pass");
        assert_eq!(audit[0]["tested"], "pass");
        assert_eq!(audit[0]["merged"], j.head);
        assert_eq!(audit[0]["verification"].is_string(), bot);
        if bot {
            // 本人的讨论记录走现有整理、核实和撤回入口。
            let note = format!("交付 {} 纠正说明顺序后，读者能按步骤完成", j.a);
            call(&mut app, p, "note", json!({"text":note}))?;
            call(&mut app, p, "maintenance", json!({"op":"start"}))?;
            experience::tick(&app.db)?;
            let lessons = |app: &mut App| call(app, p, "memorySearch", json!({"kind":"lesson"}));
            let item = lessons(&mut app)?["local"][0].clone();
            assert_eq!(item["text"], note);
            let change = |op: &str| json!({"id":item["id"],"head":item["head"],"op":op});
            confirm(&mut app, p, "lesson", change("verify"))?;
            assert!(!lessons(&mut app)?["local"][0]["verified"].is_null());
            confirm(&mut app, p, "lesson", change("withdraw"))?;
            assert_eq!(lessons(&mut app)?["local"], json!([]));
            let correction = format!("纠正交付 {} 的结论，仍有步骤缺少前提", j.a);
            call(&mut app, p, "note", json!({"text":correction}))?;
            experience::tick(&app.db)?;
            let revised = lessons(&mut app)?["local"][0].clone();
            assert_eq!(revised["text"], correction);
            assert!(revised["verified"].is_null());
        }
        drop(app);
        app = open()?;
        assert_eq!(
            call(&mut app, p, "evidence", json!({"id":task}))?,
            audit
        );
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
        for target in [&task, &proposal].into_iter().take(if bot { 2 } else { 0 }) {
            assert_eq!(
                view["feed"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|event| event["target"] == *target
                        && event["type"] == "verified"
                        && event["text"].as_str().is_some_and(|text| text.contains(&j.a)))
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
        } else {
            assert_eq!(card["discoveries"], json!([]));
        }
        assert!(jobs(&app.db)?.is_empty());
        // 后继从新基线准备，用完后收回，不占用下一轮的额度。
        prepare(&mut app, p, &follower)?;
        let next = execute(&mut app, "prepare")?;
        let worker = root.0.join(&next.a).join("worker");
        assert_eq!(workspace::git(&worker, &["rev-parse", "HEAD"])?, j.head);
        call(
            &mut app,
            p,
            "cancel",
            json!({"id":follower,"rev":1,"attempt":next.a}),
        )?;
    }
    Ok(())
}
