use super::*;

fn repository() -> Result<Temp> {
    let dir = Temp(
        env::temp_dir()
            .canonicalize()?
            .join(format!("rota-w1-{}", id())),
    );
    fs::create_dir(&dir.0)?;
    workspace::git(&dir.0, &["init", "-b", "main"])?;
    fs::write(dir.0.join("task.txt"), "普通文件")?;
    workspace::git(&dir.0, &["add", "task.txt"])?;
    workspace::git(&dir.0, &["commit", "-m", "测试基线"])?;
    Ok(dir)
}
#[test]
fn w1_boards() -> Result<()> {
    let root = Temp(env::temp_dir().join(id()));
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
        f1_confirm(app, project, "bindRepository", body)?;
    }
    let mut cards = Vec::new();
    for project in [p, &q] {
        let body = ordinary(app, project)?;
        assert!(call(app, project, "run", body.clone()).is_err());
        assert!(call(app, project, "prepareTask", body.clone()).is_err());
        f1_confirm(app, project, "prepareTask", body.clone())?;
        assert!(f1_confirm(app, project, "prepareTask", body.clone()).is_err());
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
        assert!(!worker.join("layout.json").exists());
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
    dependency_scenario(|app, p| {
        let dir = repository()?;
        let second = repository()?;
        let q = call(app, "global", "project", json!({"name":"同名隔离"}))?["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let links = Temp(env::temp_dir().join(id()));
        fs::create_dir(&links.0)?;
        let link = links.0.join("link");
        std::os::unix::fs::symlink(&second.0, &link)?;
        assert!(f1_confirm(app, p, "bindRepository", json!({"path":link})).is_err());
        fs::remove_file(link)?;
        let traversal = links.0.join("..").join(second.0.file_name().unwrap());
        assert!(f1_confirm(app, p, "bindRepository", json!({"path":traversal})).is_err());
        let binding = json!({"path":dir.0});
        f1_confirm(app, p, "bindRepository", binding.clone())?;
        assert!(f1_confirm(app, &q, "bindRepository", binding).is_err());
        assert!(f1_confirm(app, p, "bindRepository", json!({"path":second.0})).is_err());
        f1_confirm(app, &q, "bindRepository", json!({"path":second.0}))?;
        let body = ordinary(app, p)?;
        assert!(f1_confirm(app, &q, "prepareTask", body.clone()).is_err());
        let task = field(&body, "id", 64)?;
        assert!(claim_kind(&app.db, Some((p, task)), FLOOR + COST - 1, true).is_err());
        assert_eq!(count(&app.db, "select count(*) from attempt"), 0);
        f1_confirm(app, p, "prepareTask", body.clone())?;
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
        assert!(f1_confirm(app, &q, "prepareTask", other.clone()).is_err());
        assert!(
            claim_kind(
                &app.db,
                Some((&q, field(&other, "id", 64)?)),
                GLOBAL + FLOOR,
                true
            )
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
fn w1_confirmation_and_pause() -> Result<()> {
    dependency_scenario(|app, p| {
        let dir = repository()?;
        let mut request = json!({"project":p,"cmd":"bindRepository","body":{"path":dir.0},"request":id(),"preview":app.owner});
        let preview = app.call(&request)?;
        request.as_object_mut().unwrap().remove("preview");
        request["ticket"] = preview["ticket"].clone();
        workspace::git(&dir.0, &["commit", "--allow-empty", "-m", "确认期间变化"])?;
        assert!(app.call(&request).is_err());
        assert!(app.call(&request).is_err());
        assert!(workspace::repository::binding(&app.db, p)?.is_none());
        f1_confirm(app, p, "bindRepository", json!({"path":dir.0}))?;
        let body = ordinary(app, p)?;
        let blocked = call(
            app,
            p,
            "create",
            json!({"title":"等待前置","deps":[body["id"]]}),
        )?;
        let dependent = json!({"id":blocked["id"],"rev":1});
        call(app, p, "ready", dependent.clone())?;
        assert!(f1_confirm(app, p, "prepareTask", dependent).is_err());
        f1_confirm(app, p, "prepareTask", body)?;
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
    dependency_scenario(|app, p| {
        let large = repository()?;
        let links = repository()?;
        fs::File::create_new(large.0.join("large"))?.set_len(COST as u64)?;
        std::os::unix::fs::symlink(large.0.join("task.txt"), links.0.join("escape"))?;
        let project = call(app, "global", "project", json!({"name":"链接项目"}))?;
        let q = field(&project, "id", 64)?;
        for (project, dir, reason) in [(p, &large, "预留额度"), (q, &links, "禁止链接")] {
            workspace::git(&dir.0, &["add", "."])?;
            workspace::git(&dir.0, &["commit", "-m", "禁止检出"])?;
            f1_confirm(app, project, "bindRepository", json!({"path":dir.0}))?;
            let body = ordinary(app, project)?;
            f1_confirm(app, project, "prepareTask", body)?;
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
