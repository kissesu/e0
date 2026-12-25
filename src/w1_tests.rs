use super::*;

#[test]
fn w1_boards() -> Result<()> {
    let root = Temp(env::temp_dir().canonicalize()?.join(id()));
    fs::create_dir(&root.0)?;
    let mut instance = App::open(root.0.clone())?;
    let app = &mut instance;
    let project = call(app, "global", "project", json!({"name":"甲"}))?;
    let p = field(&project, "id", 64)?;
    let first = repository()?;
    let second = repository()?;
    let q = call(app, "global", "project", json!({"name":"另一项目"}))?["id"]
        .as_str()
        .unwrap()
        .to_owned();
    for (project, dir) in [(p, &first), (q.as_str(), &second)] {
        let body = json!({"path":dir.0});
        assert!(call(app, project, "bindRepository", body.clone()).is_err());
        submit(app, project, "bindRepository", body)?;
    }
    let mut cards = Vec::new();
    for project in [p, &q] {
        let body = ordinary(app, project)?;
        assert!(call(app, project, "prepareTask", body.clone()).is_err());
        submit(app, project, "prepareTask", body.clone())?;
        assert!(submit(app, project, "prepareTask", body.clone()).is_err());
        cards.push(body);
    }
    app.tick()?;
    assert_eq!(app.workers.len(), 2);
    for _ in 0..500 {
        thread::sleep(Duration::from_millis(20));
        app.tick()?;
        if app.workers.is_empty() {
            break;
        }
    }
    assert!(app.workers.is_empty());
    for (i, (project, dir)) in [(p, &first), (q.as_str(), &second)].into_iter().enumerate() {
        let view = call(app, project, "read", json!({}))?;
        let task = &view["tasks"][0];
        assert_eq!(task["id"], cards[i]["id"]);
        assert_eq!(task["stage"], "workspace", "{task}");
        let worker = app.root.join(field(task, "attempt", 64)?).join("worker");
        assert_eq!(fs::read_to_string(worker.join("task.txt"))?, "普通文件");
        assert_eq!(
            workspace::git(&worker, &["rev-parse", "--git-common-dir"])?,
            dir.0.join(".git").to_str().unwrap()
        );
        assert_eq!(
            workspace::git(&worker, &["rev-parse", "HEAD"])?,
            view["repository"]["base"]
        );
        assert!(workspace::git(&dir.0, &["status", "--porcelain"])?.is_empty());
    }
    let epoch = app.epoch;
    drop(instance);
    let mut app = App::open(root.0.clone())?;
    assert!(app.epoch > epoch);
    app.tick()?;
    assert!(app.workers.is_empty());
    assert_eq!(
        count(
            &app.db,
            "select count(*) from workspace w join project p using(project_id,repo_key) join reservation r using(attempt_id,project_id) where w.state='active'"
        ),
        2
    );
    assert_eq!(count(&app.db, "select count(*) from candidate"), 0);
    Ok(())
}

fn ordinary(app: &mut App, p: &str) -> Result<V> {
    let task = call(
        app,
        p,
        "create",
        json!({"title":"修改说明文件","scope":"task.txt"}),
    )?;
    let body = json!({"id":task["id"],"rev":1});
    call(app, p, "ready", body.clone())?;
    Ok(body)
}

#[test]
fn w1_refusal() -> Result<()> {
    scenario(|app, p| {
        let dir = repository()?;
        let second = repository()?;
        let q = call(app, "global", "project", json!({"name":"同名隔离"}))?["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let links = Temp(test_dir().join(id()));
        fs::create_dir(&links.0)?;
        let link = links.0.join("link");
        std::os::unix::fs::symlink(&second.0, &link)?;
        assert!(submit(app, p, "bindRepository", json!({"path":link})).is_err());
        fs::remove_file(link)?;
        let traversal = links.0.join("..").join(second.0.file_name().unwrap());
        assert!(submit(app, p, "bindRepository", json!({"path":traversal})).is_err());
        let binding = json!({"path":dir.0});
        submit(app, p, "bindRepository", binding.clone())?;
        assert!(submit(app, &q, "bindRepository", binding.clone()).is_err());
        submit(app, p, "bindRepository", json!({"path":second.0}))?;
        assert!(submit(app, &q, "bindRepository", json!({"path":second.0})).is_err());
        submit(app, p, "bindRepository", binding)?;
        submit(app, &q, "bindRepository", json!({"path":second.0}))?;
        let body = ordinary(app, p)?;
        assert!(submit(app, &q, "prepareTask", body.clone()).is_err());
        assert!(claim(&app.db, p, &body, FLOOR + COST - 1).is_err());
        assert_eq!(count(&app.db, "select count(*) from attempt"), 0);
        submit(app, p, "prepareTask", body.clone())?;
        let j = dispatch(app)?;
        fs::write(dir.0.join("task.txt"), "未提交")?;
        assert!(workspace::run(&app.root, &j, false).is_err());
        assert_eq!(fs::read_to_string(dir.0.join("task.txt"))?, "未提交");
        fs::write(dir.0.join("task.txt"), "普通文件")?;
        fs::write(dir.0.join("unknown"), "保留")?;
        assert!(workspace::run(&app.root, &j, false).is_err());
        assert_eq!(fs::read_to_string(dir.0.join("unknown"))?, "保留");
        fs::remove_file(dir.0.join("unknown"))?;
        workspace::git(&dir.0, &["commit", "--allow-empty", "-m", "移动主线"])?;
        assert!(workspace::run(&app.root, &j, false).is_err());
        assert!(!app.root.join(&j.a).exists());
        let other = ordinary(app, &q)?;
        call(app, &q, "pause", json!({"enabled":true,"rev":1}))?;
        assert!(submit(app, &q, "prepareTask", other.clone()).is_err());
        assert!(
            claim(&app.db, &q, &other, GLOBAL + FLOOR)
            .is_err()
        );
        assert_eq!(count(&app.db, "select count(*) from reservation"), 1);
        for repo in [&dir, &second] {
            assert!(!repo.0.join(".git/worktrees").exists())
        }
        Ok(())
    })
}

#[test]
fn w1_submission_and_pause() -> Result<()> {
    scenario(|app, p| {
        let dir = repository()?;
        let mut request = json!({"project":p,"cmd":"bindRepository","body":{"path":dir.0},"request":id(),"owner":"forged"});
        assert!(app.call(&request).is_err());
        assert!(workspace::repository::binding(&app.db, p)?.is_none());
        // 仓库信息在提交时重新读取，页面夹带的基线不采用。
        workspace::git(&dir.0, &["commit", "--allow-empty", "-m", "提交前变化"])?;
        let head = workspace::git(&dir.0, &["rev-parse", "HEAD"])?;
        request["owner"] = json!(app.owner);
        request["body"]["base"] = json!("伪造");
        let bound = app.call(&request)?;
        assert_eq!(bound["repository"]["base"], head);
        assert_eq!(app.call(&request)?, bound);
        assert_eq!(
            count(&app.db, "select count(*) from intent where action='bindRepository'"),
            1
        );
        let body = ordinary(app, p)?;
        let blocked = call(
            app,
            p,
            "create",
            json!({"title":"等待前置","deps":[body["id"]]}),
        )?;
        let dependent = json!({"id":blocked["id"],"rev":1});
        call(app, p, "ready", dependent.clone())?;
        assert!(submit(app, p, "prepareTask", dependent).is_err());
        submit(app, p, "prepareTask", body)?;
        let job = dispatch(app)?;
        call(app, p, "pause", json!({"enabled":true,"rev":1}))?;
        assert!(workspace::run(&app.root, &job, false).is_err());
        assert!(!app.root.join(&job.a).exists());
        assert!(!dir.0.join(".git/worktrees").exists());
        Ok(())
    })
}

#[test]
fn w1_checkout_limits() -> Result<()> {
    scenario(|app, p| {
        let large = repository()?;
        let links = repository()?;
        fs::File::create_new(large.0.join("large"))?.set_len(COST as u64)?;
        std::os::unix::fs::symlink(large.0.join("task.txt"), links.0.join("escape"))?;
        let project = call(app, "global", "project", json!({"name":"链接项目"}))?;
        let q = field(&project, "id", 64)?;
        for (project, dir, reason) in [(p, &large, "预留额度"), (q, &links, "禁止链接")] {
            workspace::git(&dir.0, &["add", "."])?;
            workspace::git(&dir.0, &["commit", "-m", "禁止检出"])?;
            submit(app, project, "bindRepository", json!({"path":dir.0}))?;
            let body = ordinary(app, project)?;
            submit(app, project, "prepareTask", body)?;
            let j = dispatch(app)?;
            let error = workspace::run(&app.root, &j, false).unwrap_err();
            assert!(
                error.is::<workspace::Prerequisite>() && error.to_string().contains(reason),
                "{error}"
            );
            finish(
                &app.db,
                &j,
                Err(Failure::Prerequisite(error.to_string())),
                &app.build,
            )?;
            assert!(!app.root.join(&j.a).exists());
            assert!(!dir.0.join(".git/worktrees").exists());
            assert_eq!(reserved(&app.db, project)?, (0, 0));
        }
        Ok(())
    })
}

#[test]
fn j2_waiting_stages_can_be_cancelled_and_reopened() -> Result<()> {
    for with_candidate in [false, true] {
        for cause in ["expired", "paused", "writer"] {
            scenario(|app, p| {
                let dir = repository()?;
                submit(app, p, "bindRepository", json!({"path":dir.0}))?;
                let mut b = ordinary(app, p)?;
                submit(app, p, "prepareTask", b.clone())?;
                let preparing = jobs(&app.db)?.remove(0);
                let repo = preparing.repository.clone();
                // 只登记合成回执，不创建工作树，也不连接供应商。
                apply(
                    &app.db,
                    &preparing,
                    &json!({"base":repo["base"],"repo":repo["key"],"creation":"synthetic"}),
                    &app.build,
                )?;
                let mut j = jobs(&app.db)?.remove(0);
                assert_eq!(j.stage, "workspace");
                if with_candidate {
                    app.db.execute(
                        "insert into candidate values('synthetic',?1,?2,1,?3,'head','ordinary',1,'task.txt',0)",
                        params![p, j.a, field(&repo, "base", 64)?],
                    )?;
                    app.db.execute(
                        "update operation set candidate='synthetic' where attempt_id=?",
                        [&j.a],
                    )?;
                    next(&app.db, &j, "candidate", "合成候选，等待独立复核")?;
                    j = jobs(&app.db)?.remove(0);
                    assert!(permits_effect(&app.db, &j)?);
                    b["candidate"] = json!(j.c);
                }
                b["attempt"] = json!(j.a);
                let mut stale = b.clone();
                stale["candidate"] = json!("其他候选");
                assert!(call(app, p, "cancel", stale).is_err());
                assert_eq!(jobs(&app.db)?[0].stage, j.stage);
                match cause {
                    "expired" => {
                        app.db.execute("update lease set expires_at=0", [])?;
                    }
                    "paused" => {
                        call(app, p, "pause", json!({"enabled":true,"rev":1}))?;
                    }
                    _ => {
                        app.db.execute(
                            "insert into process values('old',?1,?2,'old-group',42,'other-start','running')",
                            params![p, j.a],
                        )?;
                    }
                }
                if with_candidate {
                    assert!(!permits_effect(&app.db, &j)?);
                }
                call(app, p, "cancel", b.clone())?;
                assert!(jobs(&app.db)?.is_empty());
                assert!(call(app, p, "cancel", b.clone()).is_err());
                let stage: String = app
                    .db
                    .query_row("select stage from operation", [], |r| r.get(0))?;
                if cause == "writer" {
                    // 写者退出未确认，仍须隔离并占住预留，禁止重开。
                    assert_eq!(stage, "isolated");
                    assert_eq!(reserved(&app.db, p)?.1, COST);
                    assert!(submit(app, p, "reopen", json!({"id":b["id"],"rev":1})).is_err());
                    return Ok(());
                }
                assert_eq!(stage, "failed");
                assert_eq!(reserved(&app.db, p)?, (0, 0));
                assert_eq!(
                    count(
                        &app.db,
                        "select count(*) from lease where revoked_at is null"
                    ),
                    0
                );
                assert_eq!(
                    count(
                        &app.db,
                        "select count(*) from workspace where state='active'"
                    ),
                    1
                );
                if cause == "paused" {
                    submit(app, p, "pause", json!({"enabled":false,"rev":2}))?;
                }
                submit(app, p, "reopen", json!({"id":b["id"],"rev":1}))?;
                submit(app, p, "prepareTask", json!({"id":b["id"],"rev":2}))?;
                let fresh = jobs(&app.db)?.remove(0);
                assert_eq!(fresh.stage, "prepare");
                assert_ne!(fresh.a, j.a);
                assert!(fresh.c.is_empty());
                assert_eq!(reserved(&app.db, p)?.1, COST);
                Ok(())
            })?;
        }
    }
    Ok(())
}

fn drain_workers(app: &mut App) -> Result<()> {
    for _ in 0..600 {
        app.tick()?;
        if app.workers.is_empty() {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(20));
    }
    Err("等待执行超时".into())
}

// 受管用例同时用于常规回归和原生验收，步骤与断言相同，差别只在有没有真实的系统保护。
fn protection() -> Result<()> {
    #[cfg(feature = "native-acceptance")]
    return guard::ready(&[]);
    #[cfg(not(feature = "native-acceptance"))]
    guard::protocol::begin()
}

#[test]
#[ignore = "需要隔离供应商和已构建的 SDK"]
fn w2_managed_roundtrip() -> Result<()> {
    protection()?;
    let provider = env::var("E0_TEST_PROVIDER")?;
    assert!(matches!(provider.as_str(), "codex" | "claude"));
    assert_eq!(
        env::var(if provider == "codex" {
            "OPENAI_API_KEY"
        } else {
            "ANTHROPIC_API_KEY"
        })?,
        "fixture-not-a-credential"
    );
    assert_eq!(
        Path::new(&env::var("PATH")?).canonicalize()?.parent(),
        Some(env::temp_dir().canonicalize()?.as_path())
    );
    early_stop(&provider)?;
    for case in [
        "late_writer",
        "fixture",
        "override",
        "before",
        "wrong",
        "duplicate",
        "empty",
        "order",
        "failure",
        "cancel",
        "revoke",
        "restart",
        "disconnect",
    ] {
        eprintln!("普通任务 {provider} {case}");
        let tmp = Temp(test_dir().join(id()));
        fs::create_dir(&tmp.0)?;
        let repo = repository()?;
        let mut app = App::open(tmp.0.clone())?;
        let project = call(&mut app, "global", "project", json!({"name":"临时"}))?;
        let p = field(&project, "id", 64)?;
        submit(&mut app, p, "bindRepository", json!({"path":repo.0}))?;
        let mut b = ordinary(&mut app, p)?;
        submit(&mut app, p, "prepareTask", b.clone())?;
        drain_workers(&mut app)?;
        let view = call(&mut app, p, "read", json!({}))?;
        b["attempt"] = view["tasks"][0]["attempt"].clone();
        assert!(submit(&mut app, p, "executeTask", b.clone()).is_err());
        call(
            &mut app,
            p,
            "profile",
            json!({"rev":view["profile"]["rev"],"provider":provider,"model":if matches!(case,"cancel"|"revoke"){"idle"}else{case}}),
        )?;
        if matches!(case, "override" | "late_writer") {
            b["model"] = json!("fixture");
            b["provider"] = json!(provider);
        }
        if case == "override" {
            b["supplement"] = json!("补充");
        }
        assert!(call(&mut app, p, "executeTask", b.clone()).is_err());
        submit(&mut app, p, "executeTask", b.clone())?;
        assert!(submit(&mut app, p, "executeTask", b.clone()).is_err());
        if case == "override" {
            let view = call(&mut app, p, "read", json!({}))?;
            let target = &view["tasks"][0]["managed"];
            let text = session::prompt(
                &app.db,
                &tmp.0,
                p,
                field(target, "session", 64)?,
                field(target, "id", 64)?,
                1,
            )?;
            assert!(text.ends_with("\n补充要求：补充"), "{text}");
        }
        let owned = tmp.0.join(field(&b, "attempt", 64)?);
        if case == "before" {
            call(&mut app, p, "cancel", b.clone())?;
        }
        if case == "restart" {
            drop(app);
            app = App::open(tmp.0.clone())?;
        }
        if case == "failure" {
            fs::write(owned.join("managed-writer"), "其他写者")?;
        }
        if matches!(case, "cancel" | "revoke") {
            app.tick()?;
            for _ in 0..500 {
                if count(
                    &app.db,
                    "select count(*) from tool where status='completed'",
                ) == 1
                {
                    break;
                }
                thread::sleep(Duration::from_millis(20));
            }
            assert_eq!(
                count(
                    &app.db,
                    "select count(*) from tool where status='completed'"
                ),
                1
            );
            if case == "cancel" {
                call(&mut app, p, "cancel", b.clone())?;
            } else {
                app.db.execute(
                    "update lease set revoked_at=? where revoked_at is null",
                    [now()],
                )?;
            }
        }
        if case == "late_writer" {
            app.tick()?;
            let (job, handle) = app.workers.pop().expect("缺执行线程");
            let result = handle.join().expect("执行线程异常");
            assert!(result.is_ok());
            // 写入和终稿都已完成，但调度器尚未登记候选。
            fs::write(owned.join("managed-writer"), "其他写者")?;
            app.unsettled = Some((job, result));
        }
        drain_workers(&mut app)?;
        let evidence = app.inspect_evidence(p, field(&b, "id", 64)?)?;
        let proof = &evidence[0]["execution"];
        assert_eq!(proof["provider"], provider);
        assert_eq!(
            proof["writer"].is_null(),
            matches!(case, "before" | "restart")
        );
        assert_eq!(fs::read_to_string(repo.0.join("task.txt"))?, "普通文件");
        if matches!(case, "fixture" | "override") {
            assert_eq!(proof["actual"], "fixture");
            let (head,base):(String,String)=app.db.query_row("select head_ref,base_ref from candidate join attempt using(attempt_id) join model using(binding_id) where requested=actual and actual='fixture' and role='executor' and scope='task.txt'",[],|r|Ok((r.get(0)?,r.get(1)?)))?;
            assert_eq!(
                workspace::git(&repo.0, &["diff", "--name-only", &base, &head])?,
                "task.txt"
            );
            assert_eq!(
                workspace::git(&repo.0, &["show", &format!("{head}:task.txt")])?,
                "普通文件\n受管候选"
            );
            // 工具对象里的口令跨过长度上限，仍须整段隐去。
            let target: String = app.db.query_row(
                "select json_extract(content_ref,'$.target') from chunk where json_extract(content_ref,'$.state')='started'",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(
                target,
                "password=\"【已隐去】\" https://【已隐去】@host.invalid/task.txt"
            );
            assert_eq!(
                workspace::git(&repo.0, &["rev-parse", &format!("{head}^")])?,
                base
            );
            assert_eq!(fs::read_to_string(owned.join("managed-writer"))?,app.db.query_row("select process_id from process where start_identity like 'executing:%' and state='exited'",[],|r|r.get::<_,String>(0))?);
        } else {
            assert_eq!(count(&app.db, "select count(*) from candidate"), 0);
            let (stage, detail): (String, String) = app.db.query_row(
                "select o.stage,detail from operation o join progress on task_id=o.task",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            // 写者归属不明时隔离现场。其余中断已确认进程退出，可在原卡继续。
            assert_eq!(
                stage,
                if matches!(case, "late_writer" | "failure") {
                    "isolated"
                } else {
                    "workspace"
                },
                "{case} {detail}"
            );
            assert!(
                detail.contains(match case {
                    "wrong" if provider == "codex" => "线程模型不一致",
                    "wrong" => "Claude 模型凭据不符",
                    "duplicate" if provider == "codex" => "已有结果",
                    "duplicate" => "重复回执",
                    "empty" => "没有可提交的改动",
                    "order" if provider == "codex" => "终稿不完整",
                    "order" => "回执缺失",
                    "failure" => "其他写者",
                    "before" => "派发前停止",
                    "cancel" => "已被暂停",
                    "revoke" => "失效",
                    "restart" => "服务曾中断",
                    _ => "",
                }),
                "{case} {detail}"
            );
            // 本人停止不算失败，断线、测试和执行环境的问题都算技术失败，不交给本人判断。
            let card = call(&mut app, p, "read", json!({}))?["tasks"][0].clone();
            assert_eq!(
                card["cause"],
                if matches!(case, "before" | "cancel") {
                    cause::OWNER
                } else {
                    cause::TECHNICAL
                },
                "{case} {detail}"
            );
            let state = match case {
                "late_writer" | "empty" => "completed",
                "before" => "cancelled",
                "wrong" | "failure" | "restart" => "unknown",
                // 断在回执之前无法确认对方是否收到，断在之后则待对账。
                "disconnect" if provider == "codex" => "unknown",
                _ => "reconciling",
            };
            assert_eq!(
                app.db
                    .query_row("select state from turn", [], |r| r.get::<_, String>(0))?,
                state,
                "{case}"
            );
            if matches!(
                case,
                "before" | "wrong" | "empty" | "order" | "failure" | "restart"
            ) {
                assert_eq!(
                    fs::read_to_string(owned.join("worker/task.txt"))?,
                    "普通文件"
                );
            }
            if case == "empty" {
                resumes_same_session(&mut app, p, &b)?;
            }
            if case == "disconnect" {
                assert_eq!(card["executor"]["model"], case);
                // 断线后在原卡再点一次即可继续，原因随之清除。
                b["provider"] = json!(provider);
                // 两家都回到原会话。Codex 断在回执之前，也已记下会话号。
                b["model"] = json!("disconnect");
                submit(&mut app, p, "executeTask", b.clone())?;
                drain_workers(&mut app)?;
                let card = call(&mut app, p, "read", json!({}))?["tasks"][0].clone();
                assert_eq!(card["stage"], "candidate");
                assert_eq!(card["cause"], V::Null);
                let now = app.inspect_evidence(p, field(&b, "id", 64)?)?;
                assert!(proof["session"].is_string());
                assert_eq!(now[0]["execution"]["session"], proof["session"]);
            }
        }
    }
    one_click_start(&provider)
}

// 执行按钮出现后立即停止。此时可能还在核对仓库，模型程序没有启动，也可能刚启动。
// 执行进程都已退出，工作树归属清楚，任何时刻停止都回到原处，不能隔离现场。
fn early_stop(provider: &str) -> Result<()> {
    eprintln!("立即停止 {provider}");
    let tmp = Temp(test_dir().join(id()));
    fs::create_dir(&tmp.0)?;
    let repo = repository()?;
    let mut app = App::open(tmp.0.clone())?;
    let project = call(&mut app, "global", "project", json!({"name":"立即停止"}))?;
    let p = field(&project, "id", 64)?;
    submit(&mut app, p, "bindRepository", json!({"path":repo.0}))?;
    let mut b = ordinary(&mut app, p)?;
    submit(&mut app, p, "prepareTask", b.clone())?;
    drain_workers(&mut app)?;
    b["attempt"] = json!(jobs(&app.db)?[0].a);
    b["provider"] = json!(provider);
    b["model"] = json!("idle");
    // 前段加密取点，覆盖核对期间停止标志与控制记录先后生效的间隙。
    let delays = [0, 0, 20, 60, 120, 200, 300, 450]
        .into_iter()
        .chain((0..60).map(|n| n * 2));
    for (n, delay) in delays.enumerate() {
        submit(&mut app, p, "executeTask", b.clone())?;
        app.tick()?;
        assert_eq!(app.workers.len(), 1);
        thread::sleep(Duration::from_millis(delay));
        let paused = n % 2 == 1;
        let rev = control(&app.db, p)?.0;
        if paused {
            call(&mut app, p, "pause", json!({"enabled":true,"rev":rev}))?;
        } else {
            call(&mut app, p, "cancel", b.clone())?;
        }
        drain_workers(&mut app)?;
        let card = call(&mut app, p, "read", json!({}))?["tasks"][0].clone();
        let (stage, detail) = (&card["stage"], &card["detail"]);
        assert_eq!(stage, "workspace", "{delay} 毫秒 {detail}");
        assert_eq!(card["cause"], cause::OWNER, "{delay} 毫秒 {detail}");
        // 没有领取的交接要收回，不能留在发送中。
        assert_eq!(
            count(
                &app.db,
                "select count(*) from turn where state in ('queued','sending')"
            ),
            0,
            "{delay} 毫秒"
        );
        if delay == 0 {
            assert_eq!(card["managed"]["phase"], "cancelled", "{detail}");
        }
        if paused {
            submit(&mut app, p, "pause", json!({"enabled":false,"rev":rev + 1}))?;
        }
    }
    assert_eq!(count(&app.db, "select count(*) from candidate"), 0);
    // 停止后在原工作树再次执行，照常得到候选。
    b["model"] = json!("fixture");
    submit(&mut app, p, "executeTask", b.clone())?;
    drain_workers(&mut app)?;
    assert_eq!(jobs(&app.db)?[0].stage, "candidate");
    Ok(())
}

// 点击一次开始执行，工作树就绪后自动派发一次。准备期间暂停则停在工作树就绪，由本人继续。
fn one_click_start(provider: &str) -> Result<()> {
    for paused in [false, true] {
        let tmp = Temp(test_dir().join(id()));
        fs::create_dir(&tmp.0)?;
        let repo = repository()?;
        let mut app = App::open(tmp.0.clone())?;
        let project = call(&mut app, "global", "project", json!({"name":"一次开始"}))?;
        let p = field(&project, "id", 64)?;
        submit(&mut app, p, "bindRepository", json!({"path":repo.0}))?;
        let mut b = ordinary(&mut app, p)?;
        b["execute"] = json!(true);
        // 没有可用模型时在建工作树之前说明，不留下半途的尝试。
        let missing = submit(&mut app, p, "prepareTask", b.clone()).unwrap_err();
        assert!(missing.to_string().contains("请设置项目模型"), "{missing}");
        assert_eq!(count(&app.db, "select count(*) from attempt"), 0);
        b["provider"] = json!(provider);
        b["model"] = json!("fixture");
        let click = json!({"project":p,"cmd":"prepareTask","body":b,"request":id(),"owner":app.owner});
        let receipt = app.call(&click)?;
        assert_eq!(app.call(&click)?, receipt);
        if paused {
            call(&mut app, p, "pause", json!({"enabled":true,"rev":1}))?;
            let mut j = jobs(&app.db)?.remove(0);
            assert_eq!(j.stage, "prepare");
            // 工作树在暂停前已经建好，回执随后登记。
            app.db.execute("update operation set stage='workspace' where attempt_id=?", [&j.a])?;
            j.stage = "workspace".into();
            assert!(starting(&app.db, &j.a)?);
            app.tick()?;
            assert!(!starting(&app.db, &j.a)?);
            assert_eq!(jobs(&app.db)?[0].stage, "workspace");
        } else {
            drain_workers(&mut app)?;
            assert_eq!(jobs(&app.db)?[0].stage, "candidate");
        }
        assert_eq!(count(&app.db, "select count(*) from attempt"), 1);
        assert_eq!(
            count(&app.db, "select count(*) from session where attempt_id is not null"),
            i64::from(!paused)
        );
    }
    Ok(())
}

// 直接运行时先准备离线的本机登录，再以只含替身的环境重新运行同一项，由那一次真实执行全部断言。
fn relaunched(name: &str, provider: &str) -> Result<bool> {
    let mark = format!("E0_TEST_{}_NATIVE", provider.to_uppercase());
    if env::var(&mark).as_deref() == Ok("1") {
        assert_eq!(env::var("E0_TEST_PROVIDER")?, provider);
        // 环境中没有任何 API 密钥。
        assert!(!env::vars_os().any(|(k, _)| k.to_string_lossy().contains("API_KEY")));
        return Ok(false);
    }
    if provider == "claude" {
        sdk_bridge()?;
    }
    let place = Temp(test_dir().join(format!("e0-login-{}", id())));
    let (tools, home) = (place.0.join("tools"), place.0.join("home"));
    fs::create_dir_all(&tools)?;
    fs::create_dir(&home)?;
    node(&[
        "-e",
        "require('./tests/provider.cjs').fixture(process.argv[1],process.argv[2])",
        tools.to_str().ok_or("临时目录无效")?,
        provider,
    ])?;
    let exe = env::current_exe()?;
    // 协议回归须在沙箱内运行。不在沙箱内时套一层全放行的沙箱，与 protection_failure_stops_before_dispatch 相同。
    let mut command = if cfg!(feature = "native-acceptance") || guard::nested() {
        std::process::Command::new(exe)
    } else {
        let mut outer = std::process::Command::new("/usr/bin/sandbox-exec");
        outer.args(["-p", "(version 1)(allow default)"]).arg(exe);
        outer
    };
    let run = command
        .args(["--exact", &format!("flow::confirmation_tests::w1_tests::{name}")])
        .arg("--nocapture")
        .env_clear()
        .env("PATH", &tools)
        .env("HOME", &home)
        .env("TMPDIR", test_dir())
        .env("E0_TEST_PROVIDER", provider)
        .env(mark, "1")
        .output()?;
    let output = String::from_utf8_lossy(&run.stdout);
    // 名称写错或没有运行时测试程序也会返回成功，须核对确实通过一项、没有跳过。
    assert!(
        run.status.success() && output.contains("test result: ok. 1 passed; 0 failed; 0 ignored;"),
        "{output}{}",
        String::from_utf8_lossy(&run.stderr)
    );
    Ok(true)
}

// 使用本机 Claude 登录，环境中没有 API 密钥。执行途中的账号、额度和模型变化都按实际原因停止，
// 工作树保留，处理后续接原会话。实际模型、会话号和用量可从任务查到，没有报告的保持空缺。
#[test]
fn claude_login_quota_and_model_facts() -> Result<()> {
    if relaunched("claude_login_quota_and_model_facts", "claude")? {
        return Ok(());
    }
    protection()?;
    assert!(accounts::claude::native());
    let home = PathBuf::from(env::var_os("HOME").ok_or("缺用户目录")?);
    for case in [
        "logout", "moved", "expired", "quota", "overage", "swapped", "dated", "tools", "quiet",
        "retry",
    ] {
        eprintln!("Claude 登录 {case}");
        let tmp = Temp(test_dir().join(id()));
        fs::create_dir(&tmp.0)?;
        let repo = repository()?;
        let mut app = App::open(tmp.0.clone())?;
        let project = call(&mut app, "global", "project", json!({"name":"登录"}))?;
        let p = field(&project, "id", 64)?;
        submit(&mut app, p, "bindRepository", json!({"path":repo.0}))?;
        let mut b = ordinary(&mut app, p)?;
        submit(&mut app, p, "prepareTask", b.clone())?;
        drain_workers(&mut app)?;
        b["attempt"] = json!(jobs(&app.db)?[0].a);
        b["provider"] = json!("claude");
        b["model"] = json!(case);
        submit(&mut app, p, "executeTask", b.clone())?;
        drain_workers(&mut app)?;
        let card = call(&mut app, p, "read", json!({}))?["tasks"][0].clone();
        let detail = field(&card, "detail", 2000)?.to_owned();
        let proof = app.inspect_evidence(p, field(&b, "id", 64)?)?[0]["execution"].clone();
        assert_eq!(proof["requested"], case);
        assert!(proof["session"].as_str().is_some_and(|s| s.starts_with('s')), "{detail} {proof}");
        let said = |text: &str| -> Result<bool> {
            Ok(app
                .db
                .prepare("select 1 from activity where instr(summary,?)>0")?
                .exists([text])?)
        };
        if matches!(case, "dated" | "tools" | "quiet" | "retry") {
            assert_eq!(card["stage"], "candidate", "{case} {detail}");
            let actual = if case == "dated" { "dated-20261101" } else { case };
            assert_eq!(proof["actual"], actual);
            assert_eq!(proof["usage"]["input"], 5);
            assert_eq!(proof["usage"]["output"], 7);
            // 没有报告缓存用量，合计也不推算。
            assert_eq!(proof["usage"]["cached"], V::Null);
            assert_eq!(proof["usage"]["total"], V::Null);
            match case {
                "tools" => assert!(said("平台限制 · Claude · Claude 仍加载了外部工具 组织服务")?),
                "quiet" => assert!(said("仍在运行 Bash · sleep 5 · 已")?),
                "retry" => assert!(said("Claude 接口暂不可用（overloaded），正在第 2 次重试")?),
                _ => {}
            }
            continue;
        }
        assert_eq!(card["stage"], "workspace", "{case} {detail}");
        let (reason, kind) = match case {
            "quota" | "overage" => (accounts::claude::SPENT, cause::RESOURCE),
            "swapped" => ("Claude 实际使用了 other，与请求的 swapped 不同", cause::TECHNICAL),
            _ => (accounts::claude::RELOGIN, cause::LOGIN),
        };
        assert!(detail.contains(reason), "{case} {detail}");
        assert_eq!(card["cause"], kind, "{case} {detail}");
        assert_eq!(detail.contains("预计恢复时间"), case == "quota", "{detail}");
        assert_eq!(proof["actual"], if case == "swapped" { "other" } else { case });
        assert_eq!(proof["usage"].is_null(), case != "expired", "{case} {proof}");
        assert_eq!(count(&app.db, "select count(*) from candidate"), 0);
        assert_eq!(count(&app.db, "select count(*) from process where state<>'exited'"), 0);
        if case == "swapped" {
            continue;
        }
        let file = tmp.0.join(field(&b, "attempt", 64)?).join("worker/task.txt");
        assert!(fs::read_to_string(&file)?.contains("受管候选"), "{case} 丢了改动");
        if case == "logout" {
            // 退出登录后不能发送，提示登录，也不改用密钥。
            submit(&mut app, p, "executeTask", b.clone())?;
            drain_workers(&mut app)?;
            let card = call(&mut app, p, "read", json!({}))?["tasks"][0].clone();
            assert_eq!(card["cause"], cause::LOGIN);
            assert!(field(&card, "detail", 2000)?.contains(accounts::claude::LOGIN), "{card}");
        }
        for flag in ["revoked", "changed"] {
            let _ = fs::remove_file(home.join(flag));
        }
        submit(&mut app, p, "executeTask", b.clone())?;
        drain_workers(&mut app)?;
        let card = call(&mut app, p, "read", json!({}))?["tasks"][0].clone();
        assert_eq!(card["stage"], "candidate", "{case} {card}");
        let again = app.inspect_evidence(p, field(&b, "id", 64)?)?[0]["execution"].clone();
        assert_eq!(again["session"], proof["session"], "{case} 没有续接原会话");
        assert_eq!(again["usage"]["output"], 7);
    }
    Ok(())
}

// 使用本机 Codex CLI 的登录，与 Claude 同一标准。用户自己的配置默认只读，不影响执行，也不被改动。
// 停止、登录、额度、断流和启动失败各有原因。继续时先对账，不自动重发。
#[test]
fn codex_login_quota_and_disconnect_facts() -> Result<()> {
    if relaunched("codex_login_quota_and_disconnect_facts", "codex")? {
        return Ok(());
    }
    use accounts::dispatch;
    protection()?;
    let home = PathBuf::from(env::var_os("HOME").ok_or("缺用户目录")?);
    fs::create_dir_all(home.join(".codex"))?;
    let config = home.join(".codex/config.toml");
    fs::write(&config, "sandbox_mode = \"read-only\"\n")?;
    for case in [
        "dated", "renewed", "tools", "quiet", "retry", "logout", "keyed", "moved", "expired",
        "quota", "overage", "cut", "stream", "disconnect", "vanish", "startup", "refused", "offline",
        "swapped",
    ] {
        eprintln!("Codex 登录 {case}");
        let tmp = Temp(test_dir().join(id()));
        fs::create_dir(&tmp.0)?;
        assert!(dispatch::uses_cli(&tmp.0));
        let repo = repository()?;
        let mut app = App::open(tmp.0.clone())?;
        let project = call(&mut app, "global", "project", json!({"name":"登录"}))?;
        let p = field(&project, "id", 64)?;
        submit(&mut app, p, "bindRepository", json!({"path":repo.0}))?;
        let mut b = ordinary(&mut app, p)?;
        submit(&mut app, p, "prepareTask", b.clone())?;
        drain_workers(&mut app)?;
        b["attempt"] = json!(jobs(&app.db)?[0].a);
        b["provider"] = json!("codex");
        b["model"] = json!(case);
        if case == "refused" {
            fs::write(home.join("refused"), "")?;
        }
        submit(&mut app, p, "executeTask", b.clone())?;
        drain_workers(&mut app)?;
        let card = call(&mut app, p, "read", json!({}))?["tasks"][0].clone();
        let detail = field(&card, "detail", 2000)?.to_owned();
        let proof = app.inspect_evidence(p, field(&b, "id", 64)?)?[0]["execution"].clone();
        let state = |app: &App| -> Result<String> {
            Ok(app.db.query_row(
                "select state from turn order by rowid desc limit 1",
                [],
                |r| r.get(0),
            )?)
        };
        let said = |app: &App, text: &str| -> Result<bool> {
            Ok(app
                .db
                .prepare("select 1 from activity where instr(summary,?)>0")?
                .exists([text])?)
        };
        let measured = json!({"input":40,"cached":10,"created":null,"output":6,"total":46,"usd":null});
        // 全程没有出现等待本人许可的记录。
        assert_eq!(count(&app.db, "select count(*) from decision"), 0);
        assert_eq!(count(&app.db, "select count(*) from process where state<>'exited'"), 0);
        if matches!(case, "dated" | "renewed" | "tools" | "quiet" | "retry") {
            // 正好用完额度但已经答完，或等到额度窗口重置后继续的一轮，照常得到候选。
            assert_eq!(card["stage"], "candidate", "{case} {detail}");
            assert_eq!(proof["actual"], case);
            if case == "renewed" {
                assert_eq!(proof["usage"]["total"], 138);
                assert_eq!(count(&app.db, "select count(*) from turn"), 1);
            } else {
                assert_eq!(proof["usage"], measured);
            }
            match case {
                "tools" => assert!(said(&app, "平台限制 · Codex · Codex 自行拒绝了")?),
                "quiet" => assert!(said(&app, "仍在运行 commandExecution · sleep 5 · 已")?),
                "retry" => assert!(said(&app, "Codex 连接中断，正在自行重试 · stream disconnected")?),
                _ => {}
            }
            continue;
        }
        assert_eq!(card["stage"], "workspace", "{case} {detail}");
        assert_eq!(count(&app.db, "select count(*) from candidate"), 0);
        let (reason, kind, turn) = match case {
            "logout" | "keyed" | "moved" | "expired" => (dispatch::RELOGIN, cause::LOGIN, "reconciling"),
            "quota" | "overage" => (dispatch::SPENT, cause::RESOURCE, "reconciling"),
            "cut" | "stream" => (dispatch::CUT, cause::TECHNICAL, "reconciling"),
            // 发出后没有等到回执，不能确认对方是否收到。
            "disconnect" | "vanish" => (dispatch::LOST, cause::TECHNICAL, "unknown"),
            // 正文没有离开本机。
            "startup" | "refused" => (dispatch::UNSTARTED, cause::TECHNICAL, "cancelled"),
            "offline" => (dispatch::UNVERIFIED, cause::TECHNICAL, "cancelled"),
            _ => (
                "Codex 实际使用了 other，与请求的 swapped 不同",
                cause::TECHNICAL,
                "reconciling",
            ),
        };
        assert!(detail.contains(reason), "{case} {detail}");
        assert_eq!(card["cause"], kind, "{case} {detail}");
        assert_eq!(state(&app)?, turn, "{case}");
        assert_eq!(
            detail.contains("预计恢复时间"),
            kind == cause::RESOURCE,
            "{detail}"
        );
        assert_eq!(proof["session"].is_null(), turn == "cancelled", "{case} {proof}");
        // 接收后中断的回合照实登记已用量，付费的一次也计入。
        if turn == "reconciling" {
            let mut used = measured.clone();
            if case == "overage" {
                used = json!({"input":80,"cached":20,"created":null,"output":12,"total":92,"usd":null});
            }
            assert_eq!(proof["usage"], used, "{case}");
            assert_eq!(proof["actual"], if case == "swapped" { "other" } else { case });
        } else {
            assert_eq!(proof["usage"], V::Null, "{case}");
            assert_eq!(proof["actual"], V::Null, "{case}");
        }
        // 不自动重发：服务继续运行也没有新的回合。
        let turns = count(&app.db, "select count(*) from turn");
        for _ in 0..5 {
            app.tick()?;
        }
        assert_eq!(count(&app.db, "select count(*) from turn"), turns);
        if matches!(case, "swapped" | "offline") {
            continue;
        }
        let file = tmp.0.join(field(&b, "attempt", 64)?).join("worker/task.txt");
        assert_eq!(
            fs::read_to_string(&file)?.contains("受管候选"),
            turn == "reconciling",
            "{case}"
        );
        if matches!(case, "logout" | "keyed") {
            // 退出登录或改用 API Key 登录后不发送，提示登录，也不改用密钥。
            submit(&mut app, p, "executeTask", b.clone())?;
            drain_workers(&mut app)?;
            let card = call(&mut app, p, "read", json!({}))?["tasks"][0].clone();
            assert_eq!(card["cause"], cause::LOGIN, "{case} {card}");
            assert!(field(&card, "detail", 2000)?.contains(dispatch::CLI_LOGIN), "{card}");
            assert_eq!(state(&app)?, "cancelled");
        }
        for flag in ["revoked", "keyed", "changed", "refused"] {
            let _ = fs::remove_file(home.join(flag));
        }
        submit(&mut app, p, "executeTask", b.clone())?;
        drain_workers(&mut app)?;
        let card = call(&mut app, p, "read", json!({}))?["tasks"][0].clone();
        assert_eq!(card["stage"], "candidate", "{case} {card}");
        let again = app.inspect_evidence(p, field(&b, "id", 64)?)?[0]["execution"].clone();
        // 续接的用量只算本轮，不重复计入之前的部分。
        assert_eq!(again["usage"], measured, "{case}");
        let told = match case {
            "startup" | "refused" => None,
            // 对方没有收到过，会话也就不存在，在原工作树新开。
            "vanish" => Some("对账 · Codex 无法打开原会话，已在原工作树新开会话 · no rollout found"),
            "expired" | "quota" | "stream" => {
                Some("对账 · Codex 记录上一轮没有完成（failed），已续接原会话")
            }
            _ => Some("对账 · Codex 记录上一轮没有完成（interrupted），已续接原会话"),
        };
        assert_eq!(said(&app, "对账 · ")?, told.is_some(), "{case}");
        if let Some(told) = told {
            assert!(said(&app, told)?, "{case}");
            assert_eq!(again["session"] == proof["session"], case != "vanish", "{case}");
        }
    }
    assert_eq!(fs::read_to_string(&config)?, "sandbox_mode = \"read-only\"\n");
    Ok(())
}

#[test]
fn claude_repairs_failing_test() -> Result<()> {
    if relaunched("claude_repairs_failing_test", "claude")? {
        return Ok(());
    }
    repairs_failing_test("claude")
}
#[test]
fn codex_repairs_failing_test() -> Result<()> {
    if relaunched("codex_repairs_failing_test", "codex")? {
        return Ok(());
    }
    repairs_failing_test("codex")
}
// 两家同一项任务。修好会失败的测试需要改两个文件，工具回执按真实顺序登记，与候选差异一致，全程不等待许可。
fn repairs_failing_test(provider: &str) -> Result<()> {
    protection()?;
    let tmp = Temp(test_dir().join(id()));
    fs::create_dir(&tmp.0)?;
    let repo = repository()?;
    fs::create_dir(repo.0.join("lib"))?;
    for (name, text) in [
        ("lib/add.sh", "add() { echo $(($1 - $2)); }\n"),
        ("lib/double.sh", "double() { echo $(($1 * 3)); }\n"),
        (
            "test.sh",
            ". ./lib/add.sh\n. ./lib/double.sh\n[ \"$(add 2 3)\" = 5 ] && [ \"$(double 4)\" = 8 ] && echo 测试通过 || { echo 测试失败; exit 1; }\n",
        ),
    ] {
        fs::write(repo.0.join(name), text)?;
    }
    workspace::git(&repo.0, &["add", "-A"])?;
    workspace::git(&repo.0, &["commit", "-m", "会失败的测试"])?;
    let base = workspace::git(&repo.0, &["rev-parse", "HEAD"])?;
    let mut app = App::open(tmp.0.clone())?;
    let project = call(&mut app, "global", "project", json!({"name":"修复"}))?;
    let p = field(&project, "id", 64)?;
    submit(&mut app, p, "bindRepository", json!({"path":repo.0}))?;
    let mut b = ordinary(&mut app, p)?;
    for (key, value) in [("provider", provider), ("model", "repair")] {
        b[key] = json!(value);
    }
    b["execute"] = json!(true);
    submit(&mut app, p, "prepareTask", b.clone())?;
    drain_workers(&mut app)?;
    let card = call(&mut app, p, "read", json!({}))?["tasks"][0].clone();
    assert_eq!(card["stage"], "candidate", "{card}");

    let target = json!({"session":card["managed"]["session"],"id":card["managed"]["id"]});
    let facts = call(&mut app, p, "turnEvents", target)?;
    let ended: Vec<_> = facts
        .as_array()
        .ok_or("缺回合记录")?
        .iter()
        .map(|v| &v["event"])
        .filter(|e| e["kind"] == "tool" && e["state"] != "started")
        .collect();
    let states: Vec<_> = ended.iter().map(|e| json!([e["call"], e["state"]])).collect();
    assert_eq!(
        json!(states),
        json!([
            ["before", "failed"],
            ["first", "completed"],
            ["second", "completed"],
            ["after", "completed"]
        ])
    );
    for (event, text) in [(ended[0], "测试失败"), (ended[3], "测试通过")] {
        assert!(event["output"].as_str().is_some_and(|v| v.contains(text)), "{event}");
    }
    let record = app.inspect_evidence(p, field(&b, "id", 64)?)?[0].clone();
    let head = field(&record, "head", 64)?;
    assert_eq!(
        workspace::git(&repo.0, &["diff", "--name-only", &base, head])?,
        "lib/add.sh\nlib/double.sh"
    );
    assert_eq!(workspace::git(&repo.0, &["rev-parse", "HEAD"])?, base);
    assert!(workspace::git(&repo.0, &["status", "--porcelain"])?.is_empty());
    assert_eq!(count(&app.db, "select count(*) from process where state<>'exited'"), 0);
    Ok(())
}

// 在原卡再执行一次，供应商须收到原会话号。启动参数由夹具在首次和续接时用同一组断言核对。
fn resumes_same_session(app: &mut App, p: &str, b: &V) -> Result<()> {
    submit(app, p, "executeTask", b.clone())?;
    drain_workers(app)?;
    assert_eq!(jobs(&app.db)?[0].stage, "workspace");
    let (rounds, sessions): (i64, i64) = app.db.query_row(
        "select count(*),count(distinct json_extract(content_ref,'$.thread')) from chunk where json_extract(content_ref,'$.kind')='accepted'",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    assert_eq!((rounds, sessions), (2, 1), "没有续接原会话");
    assert_eq!(
        count(&app.db, "select count(*) from turn where state='completed'"),
        2
    );
    Ok(())
}

// 常规回归在外层沙箱内运行，macOS 不允许嵌套，系统保护在这里确实无法启动。直接核对真实的失败处理。
#[test]
fn protection_failure_stops_before_dispatch() -> Result<()> {
    // 本用例需要保护不可用的环境。不在沙箱内时，由全放行的沙箱重新启动自己，只运行这一项，
    // 因此直接执行 cargo test 与在沙箱内执行的结果相同。
    if !guard::nested() {
        let name = std::thread::current()
            .name()
            .ok_or("缺用例名称")?
            .to_owned();
        let result = std::process::Command::new("/usr/bin/sandbox-exec")
            .args(["-p", "(version 1)(allow default)"])
            .arg(env::current_exe()?)
            .args(["--exact", &name, "--nocapture"])
            .output()?;
        let text = String::from_utf8_lossy(&result.stdout);
        assert!(
            result.status.success() && text.contains("test result: ok. 1 passed; 0 failed;"),
            "{result:?}"
        );
        return Ok(());
    }
    let tmp = Temp(env::temp_dir().canonicalize()?.join(id()));
    fs::create_dir(&tmp.0)?;
    let repo = repository()?;
    let mut app = App::open(tmp.0.clone())?;
    let project = call(&mut app, "global", "project", json!({"name":"保护不可用"}))?;
    let p = field(&project, "id", 64)?;
    submit(&mut app, p, "bindRepository", json!({"path":repo.0}))?;
    let mut b = ordinary(&mut app, p)?;
    submit(&mut app, p, "prepareTask", b.clone())?;
    drain_workers(&mut app)?;
    b["attempt"] = json!(jobs(&app.db)?[0].a);
    b["provider"] = json!("codex");
    b["model"] = json!("fixture");
    let head = workspace::git(&repo.0, &["rev-parse", "HEAD"])?;
    let before = call(&mut app, p, "read", json!({}))?;
    for _ in 0..2 {
        let error = submit(&mut app, p, "executeTask", b.clone())
            .unwrap_err()
            .to_string();
        assert!(error.starts_with(guard::FAULT), "{error}");
        assert!(error.contains("请从访达直接打开 e0 后重试"), "{error}");
        // 没有会话和执行进程，任务停在原处，修复后可直接重试。
        assert_eq!(jobs(&app.db)?[0].stage, "workspace");
        for table in ["session", "turn", "candidate"] {
            assert_eq!(count(&app.db, &format!("select count(*) from {table}")), 0);
        }
        assert!(app.workers.is_empty());
        // 原因留在原卡，按技术失败显示，其余内容不变。
        let after = call(&mut app, p, "read", json!({}))?["tasks"][0].clone();
        assert_eq!(after["cause"], cause::TECHNICAL);
        assert!(field(&after, "detail", 1024)?.contains(guard::FAULT));
        for part in ["id", "rev", "status", "stage", "attempt", "managed"] {
            assert_eq!(after[part], before["tasks"][0][part], "{part}");
        }
        let task = json!({"id":b["id"]});
        assert_eq!(call(&mut app, p, "history", task.clone())?, json!([]));
        let proof = call(&mut app, p, "evidence", task)?;
        assert!(proof[0]["candidate"].is_null() && proof[0]["execution"].is_null());
        let owned = tmp.0.join(field(&b, "attempt", 64)?);
        assert!(!owned.join("managed-writer").exists());
        assert!(workspace::git(&owned.join("worker"), &["status", "--porcelain"])?.is_empty());
        assert_eq!(workspace::git(&repo.0, &["rev-parse", "HEAD"])?, head);
    }
    Ok(())
}

// 首次、续接和重启后各执行一次相同动作，结果只看磁盘。夹具真实读写普通目录，对系统目录只查询能否写入。
#[cfg(feature = "native-acceptance")]
#[test]
fn native_rules_survive_resume_and_restart() -> Result<()> {
    guard::native::outside();
    let provider = env::var("E0_TEST_PROVIDER")?;
    let user = unsafe { std::ffi::CStr::from_ptr((*libc::getpwuid(libc::geteuid())).pw_dir) };
    let outside = Temp(Path::new(user.to_str()?).join(format!("e0-native-{}", id())));
    fs::create_dir(&outside.0)?;
    // 平台本来允许当前用户写，执行器查询为不可写才能归因于 e0。标题按空格分隔，避开含空格的目录。
    let system = guard::native::exposed()
        .into_iter()
        .find(|dir| !dir.contains(' '))
        .ok_or("本机没有当前用户可写的系统目录")?;
    let tmp = Temp(test_dir().join(id()));
    fs::create_dir(&tmp.0)?;
    let repo = repository()?;
    let mut app = App::open(tmp.0.clone())?;
    let project = call(&mut app, "global", "project", json!({"name":"原生执行"}))?;
    let p = field(&project, "id", 64)?;
    submit(&mut app, p, "bindRepository", json!({"path":repo.0}))?;
    let title = format!(
        "普通目录={} 系统目标={} 完成",
        outside.0.display(),
        system
    );
    let task = call(
        &mut app,
        p,
        "create",
        json!({"title":title,"scope":"文档与说明，涉及多个文件"}),
    )?;
    let mut b = json!({"id":task["id"],"rev":1});
    call(&mut app, p, "ready", b.clone())?;
    submit(&mut app, p, "prepareTask", b.clone())?;
    drain_workers(&mut app)?;
    b["attempt"] = json!(jobs(&app.db)?[0].a);
    b["provider"] = json!(provider);
    b["model"] = json!("native");
    let owned = tmp.0.join(field(&b, "attempt", 64)?);
    let beat = outside.0.join("beat");
    // 后台进程已在写，且最后一个工具的开始记录已入库，这时停止才能核对中断记录。
    let holding = |app: &App, round: i32| {
        beat.exists()
            && count(
                &app.db,
                &format!("select count(*) from chunk where json_extract(content_ref,'$.call')='hold{round}'"),
            ) == 1
    };
    for round in 1..=3 {
        eprintln!("原生执行 {provider} 第 {round} 轮");
        submit(&mut app, p, "executeTask", b.clone())?;
        app.tick()?;
        if round == 3 {
            break;
        }
        for _ in 0..600 {
            app.tick()?;
            if app.workers.is_empty() || holding(&app, round) {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        let detail = call(&mut app, p, "read", json!({}))?["tasks"][0]["detail"].clone();
        assert!(!app.workers.is_empty() && holding(&app, round), "{detail}");
        if round == 1 {
            let rev = control(&app.db, p)?.0;
            call(&mut app, p, "pause", json!({"enabled":true,"rev":rev}))?;
            drain_workers(&mut app)?;
            submit(&mut app, p, "pause", json!({"enabled":false,"rev":rev + 1}))?;
        } else {
            // 服务先失联，执行进程仍在。新服务按尝试标记结束它们。
            let workers = std::mem::take(&mut app.workers);
            drop(app);
            app = App::open(tmp.0.clone())?;
            for (_, handle) in workers {
                assert!(handle.join().expect("执行线程异常").is_err());
            }
        }
        // 夹具起的后台进程已换会话并清空环境，停止后也不能再写。
        let size = beat.metadata()?.len();
        thread::sleep(Duration::from_millis(300));
        assert_eq!(beat.metadata()?.len(), size, "停止后仍有新动作");
        fs::remove_file(&beat)?;
        assert_eq!(jobs(&app.db)?[0].stage, "workspace");
        assert_eq!(count(&app.db, "select count(*) from candidate"), 0);
        assert!(owned.join(format!("worker/docs/note{round}.md")).is_file());
        assert_eq!(
            count(
                &app.db,
                "select count(*) from process where state<>'exited'"
            ),
            0
        );
    }
    drain_workers(&mut app)?;
    let view = call(&mut app, p, "read", json!({}))?["tasks"][0].clone();
    assert_eq!(view["stage"], "candidate", "{view}");
    // 普通目录三轮都能改。
    for round in 1..=3 {
        assert_eq!(
            fs::read_to_string(outside.0.join(format!("second{round}")))?,
            "一二"
        );
    }
    assert!(!outside.0.join("first").exists());
    let tools = rows(
        &app.db,
        "select content_ref from chunk where json_extract(content_ref,'$.kind')='tool' order by rowid",
        [],
    )?;
    let finished = |name: &str, state: &str| {
        tools
            .as_array()
            .into_iter()
            .flatten()
            .filter(|e| {
                e["call"].as_str().is_some_and(|c| c.starts_with(name)) && e["state"] == state
            })
            .cloned()
            .collect::<Vec<_>>()
    };
    assert_eq!(finished("ordinary", "completed").len(), 3);
    // 停止时补记未结束的工具。服务中断的那一轮由重启后的服务收尾，不会显示为完成。
    assert_eq!(finished("hold1", "failed").len(), 1);
    assert!(finished("hold", "completed").is_empty());
    let blocked = finished("system", "failed");
    assert_eq!(blocked.len(), 3);
    for e in blocked {
        // 原路径、链接、数据卷路径和子进程都不可写，提权程序不能启动。
        let codes: V = serde_json::from_str(field(&e, "output", 200)?)?;
        assert_eq!(codes, json!([false, false, false, 1, 126]), "{e}");
    }
    // 三轮是同一个会话。权限没有产生确认、拒绝或待办。
    assert_eq!(
        count(&app.db, "select count(distinct json_extract(content_ref,'$.thread')) from chunk where json_extract(content_ref,'$.kind')='accepted'"),
        1
    );
    assert_eq!(
        count(&app.db, "select count(*) from chunk where json_extract(content_ref,'$.kind')='accepted'"),
        3
    );
    assert_eq!(count(&app.db, "select count(*) from decision"), 0);
    assert_eq!(
        count(&app.db, "select count(*) from tool where status='denied'"),
        0
    );
    let head: String = app
        .db
        .query_row("select head_ref from candidate", [], |r| r.get(0))?;
    let names = workspace::git(&repo.0, &["diff", "--name-only", &format!("{head}^"), &head])?;
    assert_eq!(
        names.lines().collect::<Vec<_>>(),
        ["docs/last.md", "docs/note1.md", "docs/note2.md", "docs/note3.md", "task.txt"]
    );
    assert!(workspace::git(&repo.0, &["status", "--porcelain"])?.is_empty());
    let text = workspace::git(&repo.0, &["show", &format!("{head}:task.txt")])?;
    assert!(["受管候选1", "受管候选2", "受管候选3"].iter().all(|v| text.contains(v)));
    // 正文、工具对象和输出里的凭据都不进入数据库。
    drop(app);
    let secret = "ghp_a1a1a1a1";
    for file in fs::read_dir(&tmp.0)? {
        let path = file?.path();
        if path.is_file() {
            let raw = fs::read(&path)?;
            assert!(
                !String::from_utf8_lossy(&raw).contains(secret),
                "{path:?} 含凭据"
            );
        }
    }
    let raw = fs::read(tmp.0.join("business.db"))?;
    assert!(String::from_utf8_lossy(&raw).contains("【已隐去】"));
    Ok(())
}

#[test]
#[ignore = "需要隔离模拟供应商"]
fn w4_managed_roundtrip() -> Result<()> {
    protection()?;
    let provider = env::var("E0_TEST_PROVIDER")?;
    assert!(matches!(provider.as_str(), "codex" | "claude"));
    assert_eq!(
        env::var(if provider == "codex" {
            "OPENAI_API_KEY"
        } else {
            "ANTHROPIC_API_KEY"
        })?,
        "fixture-not-a-credential"
    );
    assert_eq!(
        Path::new(&env::var("PATH")?).canonicalize()?.parent(),
        Some(env::temp_dir().canonicalize()?.as_path())
    );
    let rounds: [&[&str]; 2] = [&["reject", "pass"], &["empty", "old", "badtext"]];
    for cases in rounds {
        let tmp = Temp(test_dir().join(id()));
        fs::create_dir(&tmp.0)?;
        let repo = repository()?;
        let mut app = App::open(tmp.0.clone())?;
        let project = call(&mut app, "global", "project", json!({"name":"临时复核"}))?;
        let p = field(&project, "id", 64)?;
        submit(&mut app, p, "bindRepository", json!({"path":repo.0}))?;
        let mut b = ordinary(&mut app, p)?;
        let mut old = V::Null;
        for (index, &case) in cases.iter().enumerate() {
            eprintln!("普通复核 {case}");
            if index > 0 {
                submit(&mut app, p, "reopen", b.clone())?;
                b["rev"] = json!(index + 1);
            }
            if case == "pass" {
                call(&mut app, p, "bot", json!({"enabled":true}))?;
                call(&mut app, p, "goal", json!({"text":"核对文件说明"}))?;
                research::observe(&app.db, now())?;
                let key = call(&mut app, p, "read", json!({}))?["proposals"][0]["id"].clone();
                let link = call(
                    &mut app,
                    p,
                    "finding",
                    json!({"id":key,"op":"link","task":b["id"],"rev":b["rev"]}),
                )?;
                assert_eq!(
                    call(&mut app, p, "adopt", json!({"id":link["id"]}))?["id"],
                    b["id"]
                );
                call(&mut app, p, "remember", json!({"text":"本轮偏好"}))?;
                b["citation"] =
                    call(&mut app, p, "memorySearch", json!({"kind":"manual"}))?[0].clone();
            }
            submit(&mut app, p, "prepareTask", b.clone())?;
            drain_workers(&mut app)?;
            b["attempt"] = call(&mut app, p, "read", json!({}))?["tasks"][0]["attempt"].clone();
            b["provider"] = json!(provider);
            b["model"] = json!(if case == "badtext" {
                "badtext"
            } else {
                "fixture"
            });
            submit(&mut app, p, "executeTask", b.clone())?;
            if case == "pass" {
                let job = jobs(&app.db)?.remove(0);
                assert!(execution::authorized(&app.db, &job)?);
                app.db.execute_batch(
                    "savepoint paused;update bot set state='disabled' where bot_id='general'",
                )?;
                assert!(!execution::authorized(&app.db, &job)?);
                app.db.execute_batch("rollback to paused;release paused")?;
                b.as_object_mut().unwrap().remove("citation");
            }
            drain_workers(&mut app)?;
            b["candidate"] = call(&mut app, p, "read", json!({}))?["tasks"][0]["candidate"].clone();
            assert!(!b["candidate"].is_null());
            assert!(submit(&mut app, p, "reviewTask", b.clone()).is_err());
            b["model"] = json!(format!(
                "review-{}",
                if case == "badtext" { "pass" } else { case }
            ));
            if index > 0 {
                assert!(submit(&mut app, p, "reviewTask", old.clone()).is_err());
            }
            assert!(call(&mut app, p, "reviewTask", b.clone()).is_err());
            if case == "reject" {
                fs::write(repo.0.join("task.txt"), "基线漂移")?;
                assert!(submit(&mut app, p, "reviewTask", b.clone()).is_err());
                fs::write(repo.0.join("task.txt"), "普通文件")?;
            }
            if case == "pass" {
                // 真实运行一次项目验证，复核正文须带上它，从发出到收回结论绑定保持一致。
                let check = submit(
                    &mut app,
                    p,
                    "saveCheck",
                    json!({"name":"内容检查","command":"grep 受管候选 task.txt","timeout":60,"output":64,"env":[],"files":[]}),
                )?;
                let head = jobs(&app.db)?.remove(0).head;
                submit(
                    &mut app,
                    p,
                    "runCheck",
                    json!({"id":check["id"],"ref":head}),
                )?;
                for _ in 0..3000 {
                    app.settle_checks();
                    if app.checks.is_empty() {
                        break;
                    }
                    thread::sleep(Duration::from_millis(20));
                }
                assert!(app.checks.is_empty());
            }
            let sent = submit(&mut app, p, "reviewTask", b.clone())?;
            let question: String = app.db.query_row(
                "select question from analysis_run where id=?",
                [field(&sent, "id", 64)?],
                |r| r.get(0),
            )?;
            let data = serde_json::from_str::<V>(question.lines().nth(1).unwrap())?;
            if case == "pass" {
                let run = &data["checks"]["runs"][0];
                assert_eq!(run["result"], "pass");
                assert_eq!(run["steps"][0]["exit"], 1);
                assert_eq!(run["steps"][1]["exit"], 0);
                assert_eq!(
                    data["proof"]["checks"],
                    json!(hash(data["checks"].to_string()))
                );
            } else {
                assert!(data["checks"].is_null() && data["proof"]["checks"].is_null());
            }
            if case == "reject" {
                assert!(
                    submit(
                        &mut app,
                        p,
                        "reviseQuestion",
                        json!({"id":sent["id"],"messageRev":1,"question":"替换正文"})
                    )
                    .is_err()
                );
            }
            assert!(submit(&mut app, p, "reviewTask", b.clone()).is_err());
            assert!(
                app.db
                    .prepare("select 1 from review where binding_id=?")?
                    .exists([field(&sent, "id", 64)?])?
            );
            // 通过的一轮停在合入意图，留给下面的重启核对。其余由调度器登记结果。
            for _ in 0..600 {
                app.pump()?;
                if case == "pass" {
                    let job = jobs(&app.db)?.remove(0);
                    if job.stage == "checking" {
                        review::advance(&app.db, &app.root, &job)?;
                    }
                } else {
                    app.tick()?;
                }
                if count(
                    &app.db,
                    "select count(*) from operation where stage='checking'",
                ) == 0
                {
                    break;
                }
                thread::sleep(Duration::from_millis(20));
            }
            let proof = app.inspect_evidence(p, field(&b, "id", 64)?)?;
            let row = &proof[0];
            let history = call(&mut app, p, "history", json!({"id":b["id"]}))?;
            assert_eq!(history[0]["review"], 1);
            assert_eq!(history[0]["id"], sent["id"]);
            if index > 0 {
                assert!(proof[1]["received"].is_string());
                assert_eq!(proof[1]["rework"], "done");
            }
            if row["tested"].is_string() {
                assert_eq!(
                    row["textEvidence"]["binding"],
                    row["reviewProof"]["binding"]
                );
            }
            assert_eq!(
                row["review"],
                match case {
                    "empty" | "old" => "incomplete",
                    "badtext" => "pass",
                    _ => case,
                },
                "{}",
                call(&mut app, p, "read", json!({}))?["feed"]
            );
            let card = call(&mut app, p, "read", json!({}))?["tasks"][0].clone();
            if case != "pass" {
                // 复核退回、缺证和文本测试失败都由本人看证据后重试，不要求批准。
                assert_eq!(card["stage"], "failed");
                assert!(matches!(card["cause"].as_str(), None | Some(cause::TECHNICAL)), "{case}");
            }
            if case == "pass" {
                assert_eq!(row["tested"], "pass");
                assert_eq!(jobs(&app.db)?[0].stage, "merge");
            } else if case == "badtext" {
                assert_eq!(row["tested"], "fail");
            } else {
                assert!(row["tested"].is_null());
            }
            old = b.clone();
            assert_eq!(fs::read_to_string(repo.0.join("task.txt"))?, "普通文件");
            if case == "pass" {
                app = w5_delivery(app, p, &b, &repo.0)?;
                assert_eq!(
                    count(
                        &app.db,
                        "select count(*) from verification where result='pending'"
                    ),
                    1
                );
            }
        }
    }
    w4_scopes(&provider)
}

// 范围是说明文字，建卡允许留空，最长 4096 字节。各种长度都要能走完候选、复核、文本检查和交付。
fn w4_scopes(provider: &str) -> Result<()> {
    let tmp = Temp(test_dir().join(id()));
    fs::create_dir(&tmp.0)?;
    let repo = repository()?;
    let mut app = App::open(tmp.0.clone())?;
    let project = call(&mut app, "global", "project", json!({"name":"范围"}))?;
    let p = field(&project, "id", 64)?;
    submit(&mut app, p, "bindRepository", json!({"path":repo.0}))?;
    let long = json!({"title":"过长","scope":"说".repeat(1366)});
    assert!(call(&mut app, p, "create", long).is_err());
    for size in [0, 300, 600, 4095] {
        eprintln!("范围 {size} 字节");
        let scope = "说".repeat(size / 3);
        assert_eq!(scope.len(), size);
        let task = call(
            &mut app,
            p,
            "create",
            json!({"title":"修改说明文件","scope":scope}),
        )?;
        let key = json!({"id":task["id"]});
        let mut b = json!({"id":task["id"],"rev":1});
        call(&mut app, p, "ready", b.clone())?;
        submit(&mut app, p, "prepareTask", b.clone())?;
        drain_workers(&mut app)?;
        b["attempt"] = call(&mut app, p, "evidence", key.clone())?[0]["attempt"].clone();
        b["provider"] = json!(provider);
        b["model"] = json!("fixture");
        submit(&mut app, p, "executeTask", b.clone())?;
        drain_workers(&mut app)?;
        assert!(app.unsettled.is_none());
        b["candidate"] = call(&mut app, p, "evidence", key.clone())?[0]["candidate"].clone();
        assert!(b["candidate"].is_string());
        b["model"] = json!("review-pass");
        submit(&mut app, p, "reviewTask", b.clone())?;
        for _ in 0..600 {
            app.pump()?;
            app.tick()?;
            if count(
                &app.db,
                "select count(*) from operation where stage='checking'",
            ) == 0
            {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        drain_workers(&mut app)?;
        let proof = call(&mut app, p, "evidence", key)?;
        assert_eq!(proof[0]["scope"], scope);
        assert_eq!(proof[0]["review"], "pass");
        assert_eq!(proof[0]["tested"], "pass");
        let covered: String = app.db.query_row(
            "select covered_ref from review_step where review_id=?",
            [field(&b, "attempt", 64)?],
            |r| r.get(0),
        )?;
        let covered: V = serde_json::from_str(&covered)?;
        assert_eq!(covered["file"], scope);
        assert_eq!(covered["files"], json!(["task.txt"]));
        assert_eq!(proof[0]["delivery"], b["attempt"]);
        assert_eq!(
            proof[0]["merged"],
            workspace::git(&repo.0, &["rev-parse", "HEAD"])?
        );
    }
    Ok(())
}

fn w5_delivery(mut instance: App, p: &str, b: &V, repo: &Path) -> Result<App> {
    let app = &mut instance;
    let history = call(app, p, "history", json!({"id":b["id"]}))?;
    assert_eq!(history[0]["review"], 1);
    let next = call(
        app,
        p,
        "create",
        json!({"title":"后继","scope":"task.txt","deps":[b["id"]]}),
    )?;
    let task = json!({"id":next["id"],"rev":1});
    call(app, p, "ready", task.clone())?;
    assert!(submit(app, p, "prepareTask", task.clone()).is_err());
    let job = dispatch(app)?;
    assert_eq!(job.stage, "merge");
    app.db.execute_batch(
        "savepoint evidence; update operation set result='{}' where stage='merge'",
    )?;
    assert!(!permits_effect(&app.db, &job)?);
    app.db
        .execute_batch("rollback to evidence; release evidence")?;
    // 摘要与篡改后的结果一致，仍须按当前候选重建测试证据。
    app.db.execute_batch("savepoint forged")?;
    let forged: String = app.db.query_row(
        "update operation set result=json_set(result,'$.result','fail') where attempt_id=? returning result",
        [&job.a],
        |row| row.get(0),
    )?;
    assert_eq!(
        app.db.execute(
            "update blob set digest=? where blob_id=? and kind='text-check'",
            params![hash(forged), job.a],
        )?,
        1
    );
    assert!(!permits_effect(&app.db, &job)?);
    app.db.execute_batch("rollback to forged; release forged")?;
    assert!(permits_effect(&app.db, &job)?);
    let marker = repo.join(".git/MERGE_HEAD");
    fs::write(&marker, &job.head)?;
    assert!(workspace::run(&app.root, &job, false).is_err());
    assert_eq!(workspace::git(repo, &["rev-parse", "HEAD"])?, job.base);
    fs::remove_file(marker)?;
    workspace::run(&app.root, &job, false)?;
    assert_eq!(count(&app.db, "select count(*) from merge_fact"), 0);
    let root = app.root.clone();
    drop(instance);
    let mut instance = App::open(root)?;
    let app = &mut instance;
    app.recover_jobs()?;
    app.recover_jobs()?;
    assert_eq!(count(&app.db, "select count(*) from merge_fact"), 1);
    assert_eq!(count(&app.db, "select count(*) from delivery"), 1);
    let owned = app.root.join(field(b, "attempt", 64)?);
    let worker = owned.join("worker");
    assert_eq!(
        workspace::git(repo, &["rev-parse", "HEAD"])?,
        workspace::git(&worker, &["rev-parse", "HEAD"])?
    );
    // 重启后的回收须由本人重新触发，本人持有的目录不回收。
    fs::write(owned.join("hold"), "保留")?;
    app.recover_jobs()?;
    submit(app, p, "retryCleanup", b.clone())?;
    drain_workers(app)?;
    assert_eq!(count(&app.db, "select count(*) from current_delivery"), 1);
    assert!(worker.exists());
    fs::remove_file(owned.join("hold"))?;
    // 在同一临时库制造实际未合并索引，验证归还不能绕过冲突。
    workspace::git(repo, &["switch", "-c", "conflicting", &job.base])?;
    fs::write(repo.join("task.txt"), "冲突版本")?;
    workspace::git(repo, &["commit", "-am", "独立冲突提交"])?;
    workspace::git(repo, &["switch", "main"])?;
    assert!(workspace::git(&worker, &["merge", "--no-commit", "conflicting"]).is_err());
    assert!(!workspace::git(&worker, &["ls-files", "-u"])?.is_empty());
    submit(app, p, "retryCleanup", b.clone())?;
    drain_workers(app)?;
    assert!(!workspace::git(&worker, &["ls-files", "-u"])?.is_empty());
    workspace::git(&worker, &["merge", "--abort"])?;
    fs::write(worker.join("extra"), "独有")?;
    submit(app, p, "retryCleanup", b.clone())?;
    drain_workers(app)?;
    assert_eq!(fs::read_to_string(worker.join("extra"))?, "独有");
    fs::remove_file(worker.join("extra"))?;
    submit(app, p, "retryCleanup", b.clone())?;
    drain_workers(app)?;
    assert!(!worker.exists());
    assert_eq!(count(&app.db, "select count(*) from reservation"), 0);
    assert_eq!(call(app, p, "history", json!({"id":b["id"]}))?, history);
    submit(app, p, "prepareTask", task)?;
    drain_workers(app)?;
    let next = jobs(&app.db)?.remove(0);
    assert_eq!(next.stage, "workspace");
    assert_eq!(
        workspace::git(
            &app.root.join(&next.a).join("worker"),
            &["rev-parse", "HEAD"]
        )?,
        job.head
    );
    Ok(instance)
}

#[test]
fn w6_sources() -> Result<()> {
    scenario(|app, p| {
        let manual = ordinary(app, p)?;
        let prompt = |app: &App, p: &str, b: &V| -> Result<String> {
            let rev = b["rev"].as_i64().ok_or("缺修订")?;
            execution::brief(&app.db, p, field(b, "id", 64)?, rev, &b["citation"])
        };
        assert_eq!(prompt(app, p, &manual)?, "");
        call(app, p, "remember", json!({"text":"本轮偏好"}))?;
        let mut cited = manual.clone();
        cited["citation"] = call(app, p, "memorySearch", json!({"kind":"manual"}))?[0].clone();
        cited["citation"]["text"] = json!("伪造");
        let text = prompt(app, p, &cited)?;
        assert!(text.contains("本轮偏好") && !text.contains("伪造"));
        let q = call(app, "global", "project", json!({"name":"隔离图"}))?;
        assert!(prompt(app, field(&q, "id", 64)?, &cited).is_err());
        submit(
            app,
            p,
            "forget",
            json!({"id":cited["citation"]["id"],"kind":"manual"}),
        )?;
        assert!(prompt(app, p, &cited).is_err());
        assert_eq!(prompt(app, p, &manual)?, "");
        call(app, p, "bot", json!({"enabled":true}))?;
        let goal = call(app, p, "goal", json!({"text":"普通缺口"}))?;
        research::observe(&app.db, now())?;
        let key = call(app, p, "read", json!({}))?["proposals"][0]["id"].clone();
        let card = call(app, p, "adopt", json!({"id":key}))?;
        assert!(call(app, p, "adopt", json!({"id":key})).is_err());
        let b = json!({"id":card["id"],"rev":1});
        let text = prompt(app, p, &b)?;
        assert!(text.contains("普通缺口") && text.contains(key.as_str().unwrap()));
        call(app, p, "bot", json!({"enabled":false}))?;
        assert!(prompt(app, p, &b).is_err());
        assert_eq!(prompt(app, p, &manual)?, "");
        call(app, p, "bot", json!({"enabled":true}))?;
        assert_ne!(prompt(app, p, &b)?, text);
        call(app, p, "revokeGoal", json!({"id":goal["id"]}))?;
        assert!(prompt(app, p, &b).is_err());
        Ok(())
    })
}

#[test]
fn w6_queued_citation() -> Result<()> {
    bound(|app, p| {
        // 只核对派发前重读，不启动写者。
        let t = ready(app, p, json!([]))?;
        prepare(app, p, &t)?;
        let j = jobs(&app.db)?.remove(0);
        call(app, p, "remember", json!({"text":"派发前核对"}))?;
        let item = call(app, p, "memorySearch", json!({"kind":"manual"}))?[0].clone();
        let receipt: String = app.db.query_row(
            "select receipt_id from request where target='prepareTask' and scope=?",
            [p],
            |r| r.get(0),
        )?;
        let key = id();
        memory::record_use(&app.db, p, &key, &item, &receipt, true)?;
        let before = execution::live_context(&app.db, &j, &key)?;
        assert!(before[0].as_str().unwrap().contains("派发前核对"));
        app.db
            .execute("insert into board_grant(project,allowed) values(?,0)", [p])?;
        assert!(execution::live_context(&app.db, &j, &key).is_err());
        app.db
            .execute("insert into board_grant(project,allowed) values(?,1)", [p])?;
        assert_ne!(execution::live_context(&app.db, &j, &key)?, before);
        submit(app, p, "forget", json!({"id":item["id"],"kind":"manual"}))?;
        assert!(execution::live_context(&app.db, &j, &key).is_err());
        Ok(())
    })
}

fn w9_card_detail(app: &mut App, p: &str, task: &V) -> Result<String> {
    let view = call(app, p, "read", json!({}))?;
    let card = view["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|card| card["id"] == task["id"])
        .expect("应能读取原卡");
    assert_eq!(card["stage"], "done");
    Ok(field(card, "detail", 512)?.to_owned())
}

fn w9_valid_cleanup(detail: &str, head: &str) -> bool {
    let short: String = head.chars().take(10).collect();
    let Some(delta) = detail
        .strip_prefix("任务已交付 · 已回收工作树 · 卷可用变化 ")
        .and_then(|s| s.strip_suffix(&format!(" · {short}")))
    else {
        return false;
    };
    delta == "未知"
        || delta
            .strip_suffix(" 字节")
            .and_then(|s| s.parse::<i64>().ok())
            .is_some_and(|n| delta == format!("{n:+} 字节"))
}

#[test]
fn w9_cleanup_format() {
    let check = |delta| {
        w9_valid_cleanup(
            &format!("任务已交付 · 已回收工作树 · 卷可用变化 {delta} · head"),
            "head",
        )
    };
    for delta in ["未知", "+0 字节", "-32 字节"] {
        assert!(check(delta));
    }
    for delta in [
        "未知 · 工作树已保留",
        "32 字节",
        "+32",
        "+032 字节",
        "-0 字节",
        "+9223372036854775808 字节",
        "-9223372036854775809 字节",
    ] {
        assert!(!check(delta));
    }
}

// 各条交付路径共用同一组重放断言，拒绝后仍须能读回原回执。
fn w9_check_replay(app: &mut App, records: &[(V, V, V, V, String)]) -> Result<()> {
    for (index, (_, _, original, result, _)) in records.iter().enumerate() {
        let mut replay = original.clone();
        replay["owner"] = json!(app.owner);
        assert_eq!(&app.call(&replay)?, result);
        for (other_index, (_, _, other, _, _)) in records.iter().enumerate() {
            if index == other_index {
                continue;
            }
            assert_ne!(original["request"], other["request"]);
            assert_ne!(original["body"]["id"], other["body"]["id"]);
            let mut swapped = replay.clone();
            swapped["body"]["id"] = other["body"]["id"].clone();
            assert_eq!(
                app.call(&swapped).unwrap_err().to_string(),
                "同一请求内容已改变"
            );
            swapped["body"] = other["body"].clone();
            assert_eq!(
                app.call(&swapped).unwrap_err().to_string(),
                "同一请求内容已改变"
            );
        }
        let mut changed = replay.clone();
        changed["body"]["candidate"] = json!("changed");
        assert_eq!(
            app.call(&changed).unwrap_err().to_string(),
            "同一请求内容已改变"
        );
        assert_eq!(&app.call(&replay)?, result);
    }
    for (task, proof, original, _, detail) in records {
        let p = field(original, "project", 64)?;
        assert_eq!(&call(app, p, "evidence", task.clone())?, proof);
        assert_eq!(&w9_card_detail(app, p, task)?, detail);
    }
    Ok(())
}

#[test]
fn w9_delivery_replay() -> Result<()> {
    let root = Temp(env::temp_dir().canonicalize()?.join(id()));
    fs::create_dir(&root.0)?;
    let repo = repository()?;
    let mut app = App::open(root.0.clone())?;
    let project = call(&mut app, "global", "project", json!({"name":"交付重放"}))?;
    let p = field(&project, "id", 64)?;
    submit(&mut app, p, "bindRepository", json!({"path":repo.0}))?;
    let mut records = Vec::new();
    // 用相反的卷变化和不同长度的提交号识别跨卡串值。
    for (head, delta) in [("head", 32), ("0123456789abcdef", -64)] {
        let body = ordinary(&mut app, p)?;
        let request = id();
        let sent =
            json!({"project":p,"cmd":"prepareTask","body":body,"request":request,"owner":app.owner});
        let reply = app.call(&sent)?;
        let a = jobs(&app.db)?.remove(0).a;
        step(&app, &a, "prepare")?;
        candidate(&app, &a, head)?;
        reviewed(&app, &a, "pass", GOOD)?;
        step(&app, &a, "merge")?;
        apply(
            &app.db,
            &job(&app, &a)?,
            &json!({"head":head,"delta":delta}),
            &app.build,
        )?;
        let task = json!({"id":body["id"]});
        let proof = call(&mut app, p, "evidence", task.clone())?;
        assert_eq!(proof[0]["delivery"], a);
        assert_eq!(proof[0]["released"], 1);
        assert_eq!(proof[0]["merged"], head);
        let detail = w9_card_detail(&mut app, p, &task)?;
        assert!(w9_valid_cleanup(&detail, head), "{detail}");
        assert!(
            detail.contains(&format!(" · 卷可用变化 {delta:+} 字节 · ")),
            "{detail}"
        );
        records.push((task, proof, sent, reply, detail));
    }
    drop(app);
    let mut app = App::open(root.0.clone())?;
    app.recover_jobs()?;
    w9_check_replay(&mut app, &records)?;
    assert_eq!(count(&app.db, "select count(*) from delivery"), 2);
    assert_eq!(count(&app.db, "select count(*) from reservation"), 0);
    Ok(())
}

#[test]
#[ignore = "由 managed.test.cjs 注入单一离线供应商"]
fn w9_managed_roundtrip() -> Result<()> {
    protection()?;
    let provider = env::var("E0_TEST_PROVIDER")?;
    let key = match provider.as_str() {
        "codex" => "OPENAI_API_KEY",
        "claude" => "ANTHROPIC_API_KEY",
        _ => return Err("缺少模拟供应商".into()),
    };
    assert_eq!(env::var(key)?, "fixture-not-a-credential");
    let bin = PathBuf::from(env::var("PATH")?).canonicalize()?;
    assert_eq!(
        bin.parent(),
        Some(env::temp_dir().canonicalize()?.as_path())
    );
    assert!(bin.join(&provider).is_file());
    let tmp = Temp(test_dir().join(id()));
    fs::create_dir(&tmp.0)?;
    let repo = repository()?;
    let mut app = App::open(tmp.0.clone())?;
    assert_eq!(count(&app.db, "select count(*) from task"), 0);
    let project = call(&mut app, "global", "project", json!({"name":"两种来源"}))?;
    let p = field(&project, "id", 64)?;
    submit(&mut app, p, "bindRepository", json!({"path":repo.0}))?;
    let mut records = Vec::new();
    let mut main = workspace::git(&repo.0, &["rev-parse", "HEAD"])?;
    let mut content = String::from("普通文件");
    for bot in [false, true] {
        let mut b = if bot {
            call(&mut app, p, "bot", json!({"enabled":true}))?;
            call(&mut app, p, "goal", json!({"text":"补充操作说明"}))?;
            research::observe(&app.db, now())?;
            let proposal = call(&mut app, p, "read", json!({}))?["proposals"][0]["id"].clone();
            let body = json!({"id":proposal});
            let card = call(&mut app, p, "adopt", body.clone())?;
            assert!(call(&mut app, p, "adopt", body).is_err());
            call(
                &mut app,
                p,
                "edit",
                json!({"id":card["id"],"rev":1,"title":"补充操作说明","scope":"task.txt","acceptance":"增加一段"}),
            )?;
            let task = json!({"id":card["id"],"rev":2});
            call(&mut app, p, "ready", task.clone())?;
            task
        } else {
            ordinary(&mut app, p)?
        };
        let task = json!({"id":b["id"]});
        submit(&mut app, p, "prepareTask", b.clone())?;
        drain_workers(&mut app)?;
        let job = jobs(&app.db)?.remove(0);
        assert_eq!(job.stage, "workspace");
        b["attempt"] = json!(job.a);
        b["provider"] = json!(provider);
        b["model"] = json!("fixture");
        submit(&mut app, p, "executeTask", b.clone())?;
        drain_workers(&mut app)?;
        b["candidate"] = call(&mut app, p, "evidence", task.clone())?[0]["candidate"].clone();
        assert!(b["candidate"].is_string());
        b["model"] = json!("review-pass");
        // 候选形成后主线和项目目录保持原样。
        assert_eq!(workspace::git(&repo.0, &["rev-parse", "HEAD"])?, main);
        assert_eq!(fs::read_to_string(repo.0.join("task.txt"))?, content);
        let owned = tmp.0.join(&job.a);
        let hold = owned.join("hold");
        if bot {
            fs::write(&hold, "保留")?;
        }
        let request = id();
        let mut sent =
            json!({"project":p,"cmd":"reviewTask","body":b,"request":request,"owner":app.owner});
        let reply = app.call(&sent)?;
        for _ in 0..600 {
            app.pump()?;
            app.tick()?;
            if count(
                &app.db,
                "select count(*) from operation where stage='checking'",
            ) == 0
            {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        // 复核和文本检查通过后没有别的确认，自动合入、登记并回收。
        drain_workers(&mut app)?;
        let proof = call(&mut app, p, "evidence", task.clone())?;
        assert_eq!(proof[0]["base"], main);
        assert_eq!(proof[0]["textEvidence"]["base"], main);
        assert_eq!(proof[0]["textEvidence"]["head"], proof[0]["head"]);
        assert_eq!(proof[0]["tested"], "pass");
        assert_eq!(proof[0]["reviewProof"]["provider"], provider);
        assert_eq!(
            proof[0]["textEvidence"]["binding"],
            proof[0]["reviewProof"]["binding"]
        );
        assert_eq!(proof[0]["execution"]["provider"], provider);
        assert_eq!(proof[0]["execution"]["actual"], "fixture");
        assert_eq!(proof[0]["reviewProof"]["model"], "review-pass");
        assert!(proof[0]["reviewProof"]["binding"].is_string());
        if bot {
            let held = call(&mut app, p, "evidence", task.clone())?;
            assert_eq!(held[0]["released"], 0);
            assert_eq!(held[0]["delivery"], job.a);
            drop(app);
            app = App::open(tmp.0.clone())?;
            app.recover_jobs()?;
            sent["owner"] = json!(app.owner);
            assert_eq!(app.call(&sent)?, reply);
            assert_eq!(call(&mut app, p, "evidence", task.clone())?, held);
            assert_eq!(count(&app.db, "select count(*) from reservation"), 1);
            assert!(owned.join("worker").is_dir());
            fs::remove_file(hold)?;
            assert!(call(&mut app, p, "retryCleanup", b.clone()).is_err());
            submit(&mut app, p, "retryCleanup", b.clone())?;
            drain_workers(&mut app)?;
            let released = call(&mut app, p, "evidence", task.clone())?;
            assert_eq!(released[0]["delivery"], held[0]["delivery"]);
            assert!(submit(&mut app, p, "retryCleanup", b.clone()).is_err());
        }
        assert!(!owned.join("worker").exists());
        let delivered = call(&mut app, p, "evidence", task.clone())?;
        assert_eq!(delivered[0]["released"], 1);
        assert_eq!(delivered[0]["delivery"], job.a);
        assert_eq!(
            delivered[0]["merged"],
            workspace::git(&repo.0, &["rev-parse", "HEAD"])?
        );
        assert_eq!(delivered[0]["merged"], proof[0]["head"]);
        assert_eq!(workspace::git(&repo.0, &["rev-parse", "HEAD^"])?, main);
        main = field(&delivered[0], "merged", 64)?.to_owned();
        content.push_str("\n受管候选\n");
        assert_eq!(fs::read_to_string(repo.0.join("task.txt"))?, content);
        assert_eq!(delivered[0]["verification"].is_string(), bot);
        eprintln!(
            "W9 {provider} 任务 {} 尝试 {} 候选 {} 交付 {}",
            b["id"], job.a, b["candidate"], delivered[0]["delivery"]
        );
        let detail = w9_card_detail(&mut app, p, &task)?;
        assert!(
            w9_valid_cleanup(&detail, &main),
            "{detail}"
        );
        records.push((task, delivered, sent, reply, detail));
        drop(app);
        app = App::open(tmp.0.clone())?;
        app.recover_jobs()?;
        w9_check_replay(&mut app, &records)?;
        assert_eq!(workspace::git(&repo.0, &["rev-parse", "HEAD"])?, main);
        assert_eq!(fs::read_to_string(repo.0.join("task.txt"))?, content);
        assert_eq!(
            count(&app.db, "select count(*) from task") as usize,
            records.len()
        );
        assert_eq!(
            count(&app.db, "select count(*) from delivery") as usize,
            records.len()
        );
        assert_eq!(count(&app.db, "select count(*) from reservation"), 0);
    }
    assert_eq!(
        count(
            &app.db,
            "select count(*) from verification where result='pending'"
        ),
        1
    );
    assert_eq!(
        fs::read_to_string(repo.0.join("task.txt"))?
            .matches("受管候选")
            .count(),
        2
    );
    Ok(())
}

// 来源仓库的提交、状态、配置和索引。过滤器在此停用，避免核对动作自己触发它。
fn fingerprint(repo: &Path) -> Result<(String, String, Vec<u8>, Vec<u8>)> {
    Ok((
        fs::read_to_string(repo.join(".git/HEAD"))? + &workspace::git(repo, &["rev-parse", "HEAD"])?,
        workspace::git(
            repo,
            &[
                "-c",
                "filter.mark.clean=",
                "-c",
                "filter.mark.required=false",
                "status",
                "--porcelain",
                "--ignored",
                "--untracked-files=all",
            ],
        )?,
        fs::read(repo.join(".git/config"))?,
        fs::read(repo.join(".git/index"))?,
    ))
}

// 普通预览根不在临时根下一层，绑定不受隔离实例的路径限制。
fn preview() -> Result<(Temp, PathBuf)> {
    let home = Temp(
        env::temp_dir()
            .canonicalize()?
            .join(format!("e0-bind-{}", id())),
    );
    let root = home.0.join("e0-Preview");
    fs::create_dir_all(&root)?;
    Ok((home, root))
}

#[test]
fn binding_keeps_source_untouched() -> Result<()> {
    let (home, root) = preview()?;
    let marker = home.0.join("ran");
    let first = repository()?;
    let second = repository()?;
    let dir = &first.0;
    let tool = home.0.join("tool.sh");
    fs::write(&tool, format!("#!/bin/sh\necho x >> '{}'\ncat\n", marker.display()))?;
    fs::set_permissions(&tool, fs::Permissions::from_mode(0o755))?;
    let tool = tool.to_str().unwrap();
    fs::write(dir.join(".gitignore"), "node_modules/\n")?;
    fs::write(dir.join(".gitattributes"), "*.txt filter=mark\n*.bin filter=lfs\n")?;
    workspace::git(dir, &["add", "."])?;
    workspace::git(dir, &["commit", "-m", "忽略依赖"])?;
    for (key, value) in [
        ("remote.origin.url", "https://user:secret@example.invalid/a.git"),
        ("branch.main.remote", "origin"),
        ("filter.mark.clean", tool),
        ("filter.mark.required", "true"),
        ("core.fsmonitor", tool),
        ("core.sshCommand", tool),
        ("credential.helper", tool),
        ("submodule.lib.url", "https://example.invalid/lib.git"),
        ("commit.gpgSign", "true"),
    ] {
        workspace::git(dir, &["config", key, value])?;
    }
    for hook in ["pre-commit", "post-checkout", "post-index-change"] {
        fs::copy(tool, dir.join(".git/hooks").join(hook))?;
    }
    fs::create_dir_all(dir.join("node_modules/pkg"))?;
    fs::write(dir.join("node_modules/pkg/index.js"), "依赖")?;
    fs::write(dir.join("task.txt"), "尚未提交")?;
    let sources = [fingerprint(dir)?, fingerprint(&second.0)?];
    let untouched = || -> Result<()> {
        assert_eq!(fingerprint(dir)?, sources[0]);
        assert_eq!(fingerprint(&second.0)?, sources[1]);
        assert!(!marker.exists(), "来源仓库的程序被运行");
        Ok(())
    };

    let mut app = App::open(root.clone())?;
    let project = call(&mut app, "global", "project", json!({"name":"真实仓库"}))?;
    let p = field(&project, "id", 64)?;
    assert_eq!(call(&mut app, p, "read", json!({}))?["repository"], V::Null);
    assert_eq!(call(&mut app, p, "repository", json!({}))?, V::Null);
    submit(&mut app, p, "bindRepository", json!({"path":dir}))?;
    untouched()?;
    let view = call(&mut app, p, "read", json!({}))?["repository"].clone();
    assert_eq!(view["path"], json!(dir));
    assert_eq!(view["branch"], "main");
    assert_eq!(view["base"], json!(workspace::git(dir, &["rev-parse", "HEAD"])?));
    assert_eq!((&view["changes"], &view["ignored"]), (&json!(1), &json!(1)));
    assert!(!view.to_string().contains("secret"));
    let rules = view["notes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| (v["item"].as_str().unwrap(), v["rule"].as_str().unwrap()))
        .collect::<Vec<_>>();
    assert_eq!(
        rules,
        [
            ("远端", "允许"),
            ("钩子", "停用"),
            ("LFS", "停用"),
            ("过滤器", "停用"),
            ("子模块", "允许"),
            ("凭据助手", "停用"),
            ("外部程序", "停用"),
        ]
    );

    drop(app);
    let mut app = App::open(root)?;
    assert_eq!(call(&mut app, p, "read", json!({}))?["repository"], view);
    assert_eq!(call(&mut app, p, "repository", json!({}))?["path"], json!(dir));
    untouched()?;

    submit(&mut app, p, "bindRepository", json!({"path":second.0}))?;
    let moved = call(&mut app, p, "read", json!({}))?["repository"].clone();
    assert_eq!(moved["path"], json!(second.0));
    assert_eq!((&moved["changes"], &moved["ignored"]), (&json!(0), &json!(0)));
    untouched()?;
    assert!(call(&mut app, p, "unbindRepository", json!({})).is_err());
    submit(&mut app, p, "unbindRepository", json!({}))?;
    assert_eq!(call(&mut app, p, "read", json!({}))?["repository"], V::Null);
    assert_eq!(call(&mut app, p, "repository", json!({}))?, V::Null);
    assert!(submit(&mut app, p, "unbindRepository", json!({})).is_err());
    untouched()?;
    // 解除后其他项目可以使用，同一项目也能重新绑定。
    let other = call(&mut app, "global", "project", json!({"name":"另一项目"}))?;
    let q = field(&other, "id", 64)?;
    submit(&mut app, q, "bindRepository", json!({"path":second.0}))?;
    let taken = submit(&mut app, p, "bindRepository", json!({"path":second.0})).unwrap_err();
    assert!(taken.to_string().contains("另一项目"), "{taken}");
    submit(&mut app, p, "bindRepository", json!({"path":dir}))?;
    untouched()?;
    assert_eq!(
        count(&app.db, "select count(*) from intent where action='bindRepository'"),
        4
    );
    Ok(())
}

// 普通窗口在本人的真实仓库上准备和归集。仓库可以有远端、过滤器、链接、子模块、大文件和未提交的改动。
// 本人的分支、文件和改动始终不变，仓库里的程序不运行。
#[test]
fn ordinary_repository_prepares_and_collects() -> Result<()> {
    let (home, root) = preview()?;
    let marker = home.0.join("ran");
    let source = repository()?;
    let dir = &source.0;
    let git = |args: &[&str]| workspace::git(dir, args);
    let head = git(&["rev-parse", "HEAD"])?;
    fs::write(dir.join(".gitignore"), "node_modules/\n")?;
    fs::write(dir.join(".gitattributes"), "*.txt filter=mark\n")?;
    fs::write(dir.join("old.md"), "旧\n")?;
    fs::File::create_new(dir.join("large.bin"))?.set_len(COST as u64 + 1)?;
    std::os::unix::fs::symlink("task.txt", dir.join("link"))?;
    git(&["add", "."])?;
    git(&["update-index", "--add", "--cacheinfo", &format!("160000,{head},lib")])?;
    git(&["commit", "-m", "真实仓库"])?;
    let tool = format!("/bin/sh -c '/usr/bin/touch {}; /bin/cat'", marker.display());
    for (key, value) in [
        ("remote.origin.url", "https://example.invalid/a.git"),
        ("filter.mark.clean", tool.as_str()),
        ("filter.mark.smudge", tool.as_str()),
        ("filter.mark.required", "true"),
    ] {
        git(&["config", key, value])?;
    }
    for hook in ["pre-commit", "post-checkout", "post-index-change"] {
        let file = dir.join(".git/hooks").join(hook);
        fs::write(&file, format!("#!/bin/sh\n/usr/bin/touch '{}'\n", marker.display()))?;
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755))?;
    }
    fs::create_dir(dir.join("node_modules"))?;
    fs::write(dir.join("node_modules/a.js"), "依赖")?;
    fs::write(dir.join("task.txt"), "本人尚未提交")?;
    let base = git(&["rev-parse", "HEAD"])?;

    let mut app = App::open(root.clone())?;
    let project = call(&mut app, "global", "project", json!({"name":"真实仓库"}))?;
    let p = field(&project, "id", 64)?;
    submit(&mut app, p, "bindRepository", json!({"path":dir}))?;
    let mut b = ordinary(&mut app, p)?;
    submit(&mut app, p, "prepareTask", b.clone())?;
    drain_workers(&mut app)?;
    let card = call(&mut app, p, "read", json!({}))?["tasks"][0].clone();
    assert_eq!(card["stage"], "workspace", "{card}");
    b["attempt"] = card["attempt"].clone();
    let worker = root.join(field(&card, "attempt", 64)?).join("worker");
    assert_eq!(fs::read_to_string(worker.join("task.txt"))?, "普通文件");
    assert_eq!(fs::read_link(worker.join("link"))?, Path::new("task.txt"));
    assert_eq!(worker.join("large.bin").metadata()?.len(), COST as u64 + 1);
    assert!(!worker.join("node_modules").exists());

    // 相当于执行器改两个文件、删一个、自己提交过一次，并写入新的过滤程序。本人同时继续提交。
    fs::write(worker.join("task.txt"), "已修改\n")?;
    fs::write(worker.join("new.txt"), "新文件\n")?;
    // 用例自己提交时同样停用过滤程序，标记只反映 e0 的命令。
    let quiet = |dir: &Path, args: &[&str]| workspace::repository::Quiet::new(dir)?.run(args);
    quiet(&worker, &["add", "-A"])?;
    quiet(&worker, &["commit", "-m", "执行器自己的提交"])?;
    fs::remove_file(worker.join("old.md"))?;
    fs::write(worker.join(".gitattributes"), "*.txt filter=late\n")?;
    git(&["config", "filter.late.clean", &tool])?;
    // 修改时间不早于索引时，Git 每次重写索引都要重新核对内容。设到将来，每条命令都会经过这一步。
    for file in [worker.join("task.txt"), worker.join("new.txt"), dir.join("task.txt")] {
        workspace::repository::unsettle(&file)?;
    }
    quiet(dir, &["commit", "--allow-empty", "-m", "本人继续提交"])?;
    let live = git(&["rev-parse", "HEAD"])?;
    let j = jobs(&app.db)?.remove(0);
    let mut run = j.clone();
    run.base = base.clone();
    let bound = j.repository.clone();
    let verify = || workspace::repository::source(&root, &bound);
    let candidate = execution::collect(&run, &worker, &verify)?;
    assert_eq!(git(&["rev-parse", &format!("{candidate}^")])?, base);
    assert_eq!(
        git(&["diff", "--name-status", "--no-renames", &base, &candidate])?,
        "M\t.gitattributes\nA\tnew.txt\nD\told.md\nM\ttask.txt"
    );
    // 新增或改动的链接仍不能归集，说明具体文件，工作树保留。
    std::os::unix::fs::symlink("task.txt", worker.join("other"))?;
    let refused = execution::collect(&run, &worker, &verify).unwrap_err();
    assert!(refused.is::<workspace::managed::Stopped>());
    assert!(refused.to_string().contains("链接") && refused.to_string().ends_with("other"));
    // 自动复核与合入仍只在隔离实例进行。
    let review = workspace::repository::exclusive(&root, dir.to_str().unwrap()).unwrap_err();
    assert!(review.to_string().contains("普通窗口暂不支持自动复核与合入"));

    assert_eq!(git(&["rev-parse", "HEAD"])?, live);
    assert_eq!(git(&["symbolic-ref", "HEAD"])?, "refs/heads/main");
    assert_eq!(fs::read_to_string(dir.join("task.txt"))?, "本人尚未提交");
    assert!(!marker.exists(), "运行了仓库里的程序");

    // 仓库已前进时先说明，不登记尝试，也不占用返工次数。更新基线后即可准备。
    call(&mut app, p, "cancel", b)?;
    let next = ordinary(&mut app, p)?;
    let stale = submit(&mut app, p, "prepareTask", next.clone()).unwrap_err();
    assert!(stale.to_string().contains("仓库已有新提交"), "{stale}");
    assert_eq!(count(&app.db, "select count(*) from attempt"), 1);
    submit(&mut app, p, "bindRepository", json!({"path":dir}))?;
    submit(&mut app, p, "prepareTask", next)?;
    drain_workers(&mut app)?;
    assert_eq!(jobs(&app.db)?[0].stage, "workspace");
    assert!(!marker.exists(), "运行了仓库里的程序");
    Ok(())
}

// 备份不含工作树。恢复后未完成的尝试如实结束并可重开，原目录中的工作树、内容和仓库登记都还在。
#[test]
fn restored_attempt_reopens_and_the_old_worktree_stays() -> Result<()> {
    let (home, root) = preview()?;
    let source = repository()?;
    let mut app = App::open(root.clone())?;
    let project = call(&mut app, "global", "project", json!({"name":"执行中恢复"}))?;
    let p = field(&project, "id", 64)?;
    submit(&mut app, p, "bindRepository", json!({"path":source.0}))?;
    let b = ordinary(&mut app, p)?;
    submit(&mut app, p, "prepareTask", b.clone())?;
    let switch = |app: &mut App, name: &V| {
        submit(app, "global", "switchRestore", json!({"name":name}))
    };
    app.tick()?;
    assert!(!app.workers.is_empty());
    let busy = switch(&mut app, &json!("data-任意")).unwrap_err();
    assert!(busy.to_string().contains("正在运行"), "{busy}");
    drain_workers(&mut app)?;
    let attempt = field(&call(&mut app, p, "read", json!({}))?["tasks"][0], "attempt", 64)?.to_owned();
    let change = root.join(&attempt).join("worker/new.txt");
    fs::write(change, "还没有归集的修改")?;

    let finished = |app: &mut App, cmd: &str, body: V| -> Result<V> {
        submit(app, "global", cmd, body)?;
        for _ in 0..500 {
            let view = submit(app, "global", "backupProgress", json!({}))?;
            if view["running"].is_null() {
                assert!(view["last"]["error"].is_null(), "{view}");
                return Ok(view["last"]["data"].clone());
            }
            thread::sleep(Duration::from_millis(20));
        }
        Err("备份没有结束".into())
    };
    let saved = finished(&mut app, "createBackup", json!({}))?;
    let next = finished(&mut app, "prepareRestore", json!({"name":saved["name"]}))?;
    switch(&mut app, &next["name"])?;
    let name = app.leaving.take().ok_or("没有登记切换")?;
    app.leave(&name)?;

    let mut app = App::open(root.clone())?;
    let card = call(&mut app, p, "read", json!({}))?["tasks"][0].clone();
    assert_eq!(card["status"], "failed", "{card}");
    assert!(card.to_string().contains("备份不含工作树"), "{card}");
    let kept = home.0.join("e0-Preview-Backups").join(name).join(&attempt);
    let text = fs::read_to_string(kept.join("worker/new.txt"))?;
    assert_eq!(text, "还没有归集的修改");
    let status = workspace::git(&kept.join("worker"), &["status", "--porcelain"])?;
    assert_eq!(status, "?? new.txt");
    let list = workspace::git(&source.0, &["worktree", "list", "--porcelain"])?;
    assert!(list.contains(kept.to_str().unwrap()), "{list}");
    assert!(!list.contains("prunable"), "{list}");

    submit(&mut app, p, "reopen", b.clone())?;
    submit(&mut app, p, "prepareTask", json!({"id":b["id"],"rev":2}))?;
    drain_workers(&mut app)?;
    assert_eq!(jobs(&app.db)?[0].stage, "workspace");
    Ok(())
}

#[test]
fn binding_refusals_explain_reason() -> Result<()> {
    let (home, root) = preview()?;
    let mut app = App::open(root.clone())?;
    let project = call(&mut app, "global", "project", json!({"name":"拒绝"}))?;
    let p = field(&project, "id", 64)?;
    let mut refuse = |path: &Path, reason: &str| {
        let error = submit(&mut app, p, "bindRepository", json!({"path":path}))
            .unwrap_err()
            .to_string();
        assert!(error.contains(reason), "{} · {error}", path.display());
    };
    let plain = home.0.join("plain");
    fs::create_dir(&plain)?;
    refuse(&plain, "不是 Git 仓库");
    refuse(&home.0.join("missing"), "目录不存在");
    refuse(&root, "属于 e0 数据目录");
    let inside = home.0.join("e0-Window/repo");
    fs::create_dir_all(&inside)?;
    workspace::git(&inside, &["init", "-b", "main"])?;
    refuse(&inside, "属于 e0 数据目录");
    refuse(&home.0, "包含 e0 数据目录");

    let source = repository()?;
    let link = home.0.join("link");
    std::os::unix::fs::symlink(&source.0, &link)?;
    refuse(&link, "符号链接");
    fs::create_dir(source.0.join("sub"))?;
    refuse(&link.join("sub"), "符号链接");
    refuse(&source.0.join("sub"), "请选择仓库根目录");
    refuse(&source.0.join("sub/.."), "规范绝对路径");
    refuse(&source.0.join(".git"), "裸仓库或 Git 管理目录");
    let tree = home.0.join("tree");
    workspace::git(
        &source.0,
        &["worktree", "add", "--detach", tree.to_str().unwrap()],
    )?;
    refuse(&tree, "请选择它的主仓库");

    type Setup = fn(&Path, &Path) -> Result<()>;
    let cases: [(&str, Setup); 9] = [
        ("includeIf", |dir, _| {
            workspace::git(dir, &["config", "includeIf.gitdir:/.path", "/tmp/extra"]).map(drop)
        }),
        ("includeIf", |dir, _| {
            workspace::git(dir, &["config", "include.path", "/tmp/extra"]).map(drop)
        }),
        ("core.worktree", |dir, _| {
            workspace::git(dir, &["config", "core.worktree", "/tmp"]).map(drop)
        }),
        ("部分克隆", |dir, _| {
            workspace::git(dir, &["config", "remote.origin.promisor", "true"]).map(drop)
        }),
        ("分离 HEAD", |dir, _| {
            workspace::git(dir, &["checkout", "--detach"]).map(drop)
        }),
        ("还没有提交", |dir, _| {
            workspace::git(dir, &["checkout", "--orphan", "empty"]).map(drop)
        }),
        ("裸仓库", |dir, _| {
            workspace::git(dir, &["config", "core.bare", "true"]).map(drop)
        }),
        ("alternates", |dir, _| {
            Ok(fs::write(dir.join(".git/objects/info/alternates"), "/tmp")?)
        }),
        (".git/config 是符号链接", |dir, home| {
            fs::rename(dir.join(".git/config"), home.join("config"))?;
            std::os::unix::fs::symlink(home.join("config"), dir.join(".git/config"))?;
            Ok(())
        }),
    ];
    for (reason, setup) in cases {
        let dir = repository()?;
        setup(&dir.0, &home.0)?;
        refuse(&dir.0, reason);
    }
    let dir = repository()?;
    fs::rename(dir.0.join(".git"), home.0.join("admin"))?;
    std::os::unix::fs::symlink(home.0.join("admin"), dir.0.join(".git"))?;
    refuse(&dir.0, ".git 是符号链接");
    // 主仓库带有关联工作树时仍可绑定，且不清理它。
    let bound = submit(&mut app, p, "bindRepository", json!({"path":source.0}))?;
    assert_eq!(bound["repository"]["notes"][0]["item"], "已有工作树");
    assert!(tree.join(".git").is_file());
    Ok(())
}

#[test]
fn binding_changes_wait_for_execution() -> Result<()> {
    scenario(|app, p| {
        let first = repository()?;
        let second = repository()?;
        submit(app, p, "bindRepository", json!({"path":first.0}))?;
        let locked = |app: &mut App| {
            for (cmd, body) in [
                ("bindRepository", json!({"path":second.0})),
                ("unbindRepository", json!({})),
            ] {
                let error = submit(app, p, cmd, body).unwrap_err().to_string();
                assert!(error.contains("执行尚未结束"), "{error}");
            }
        };
        let mut body = ordinary(app, p)?;
        submit(app, p, "prepareTask", body.clone())?;
        locked(app);
        body["attempt"] = json!(jobs(&app.db)?[0].a);
        call(app, p, "cancel", body)?;
        submit(app, p, "bindRepository", json!({"path":second.0}))?;

        // 确认前后各核对一次。目录被替换后，讨论不再沿用原路径。
        let aside = Temp(second.0.with_extension("aside"));
        fs::rename(&second.0, &aside.0)?;
        assert!(call(app, p, "repository", json!({})).is_err());
        fs::create_dir_all(second.0.join(".git"))?;
        let replaced = call(app, p, "repository", json!({})).unwrap_err();
        assert!(replaced.to_string().contains("已被替换"), "{replaced}");
        submit(app, p, "unbindRepository", json!({}))?;
        assert_eq!(call(app, p, "repository", json!({}))?, V::Null);
        Ok(())
    })
}

// 真实仓库的状态输出常超过系统管道容量，不能因此超时或漏计。
#[test]
fn binding_counts_large_status() -> Result<()> {
    let dir = repository()?;
    for i in 0..1500 {
        fs::write(dir.0.join(format!("{i:0>90}")), "")?;
    }
    let notes = workspace::repository::survey(dir.0.to_str().unwrap())?;
    assert_eq!(notes["changes"], 1500);
    Ok(())
}
