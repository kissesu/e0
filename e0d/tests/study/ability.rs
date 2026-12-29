use super::*;
use anyhow::{Context, ensure};
use std::path::PathBuf;

fn pair(lab: &Lab) -> Result<Value> {
    let before = lab.next()?;
    let revision = lab.register()?;
    let after = lab.next()?;
    Ok(
        json!({"before":before["id"],"after":after["id"],"ability_id":revision["id"],"goal_id":lab.goal}),
    )
}

/// 只供显式发起的离线多进程验收。接收方在验收结束时一起回收隔离目录。
#[test]
#[ignore = "须明确提供全新试验目录"]
fn export_source() -> Result<()> {
    let dest =
        PathBuf::from(std::env::var_os("E0_STUDY_FIXTURE").context("未给出 E0_STUDY_FIXTURE")?);
    ensure!(
        dest.is_absolute() && !dest.try_exists()?,
        "只可建立全新隔离目录"
    );
    let mut builder = tempfile::Builder::new();
    let dir = builder
        .prefix(dest.file_name().context("缺少目录名")?)
        .rand_bytes(0)
        .tempdir_in(dest.parent().context("缺少隔离区域")?)?;
    let store = Store::create(dir.path())?;
    store.write(|db| ensemble::init(db, &store.root))?;
    let mut lab = Lab {
        _dir: dir,
        store,
        goal: String::new(),
    };
    lab.goal = lab.create_goal()?;
    let info = pair(&lab)?;
    fs::write(
        lab.store.root.join("fixture.json"),
        serde_json::to_vec(&info)?,
    )?;
    println!("{info}");
    let _ = lab._dir.keep();
    Ok(())
}

#[test]
fn an_ablation_keeps_the_same_knowledge_without_the_removed_file_or_transcripts() -> Result<()> {
    let source = Lab::new()?;
    let pair = pair(&source)?;
    let test =
        |task: &Value| e0d::study::execute("freeze", &source.store.root, &json!({"task_id":task}));
    let before = test(&pair["before"])?;
    let after = test(&pair["after"])?;
    assert_eq!(before["configs"], after["configs"]);
    assert_eq!(before["abilities"], json!([]));
    assert_eq!(after["abilities"][0]["id"], pair["ability_id"]);
    assert_eq!(after["abilities"][0]["origin"], "unknown");
    for token in [
        "broken.json",
        "gap.json",
        "\"failure_observed\":",
        "核查本次数据",
        "核查目标事件",
    ] {
        assert!(
            !after.to_string().contains(token),
            "冻结材料包含原例或会话 {token}"
        );
    }
    let base = tempfile::Builder::new()
        .prefix("e0-study-")
        .tempdir_in("/tmp")?;
    let mut datasets = std::collections::HashSet::new();
    for (frozen, disabled, want) in [
        (&before, "", false),
        (&after, "", true),
        (&after, field(&pair, "ability_id"), false),
    ] {
        let dir = tempfile::tempdir_in(base.path())?;
        let p = json!({"frozen":frozen,"model":"test","effort":"low","disabled_ability":disabled,
            "protected_roots":[base.path(),source.store.root]});
        let got = e0d::study::execute("prepare", dir.path(), &p)?;
        assert!(datasets.insert(got["dataset"].to_string()));
        assert_eq!(got["config_hash"], before["config_hash"]);
        assert_eq!(got["knowledge_hash"], before["knowledge_hash"]);
        assert!(e0d::study::execute("prepare", dir.path(), &p).is_err());
        let store = Store::create(dir.path())?;
        let lab = Lab {
            _dir: dir,
            store,
            goal: source.goal.clone(),
        };
        lab.store.read(|db| {
            for table in [
                "messages",
                "jobs",
                "sessions",
                "attempts",
                "member_calls",
                "follows",
                "config_drafts",
            ] {
                assert_eq!(
                    db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r
                        .get::<_, i64>(0))?,
                    0
                );
            }
            assert_eq!(
                db.query_row(
                    "SELECT count(*) FROM tasks WHERE origin<>'study'",
                    [],
                    |r| r.get::<_, i64>(0)
                )?,
                0
            );
            assert_eq!(
                db.query_row(
                    "SELECT count(*) FROM tasks t JOIN events e ON e.task_id=t.id
                     WHERE t.origin='study' AND t.state='done' AND e.kind='task.completed'
                       AND json_extract(e.data,'$.rev')=t.rev",
                    [],
                    |r| r.get::<_, i64>(0)
                )?,
                1
            );
            Ok(())
        })?;
        let job = lab.next()?;
        assert!(!field(&job, "context").contains("需要复用已有方法时"));
        let search = lab.call(&job, "e0_ability_search", json!({}))?;
        let key = field(&pair, "ability_id");
        let command = lab.call(
            &job,
            "e0_ability_use",
            json!({"id":key,"reason":"核对隔离范围","args":["new.json"],"discovery":search["id"]}),
        );
        assert_eq!(command.is_ok(), want);
        assert_eq!(lab.paths(&job)?.len(), usize::from(want));
        if want {
            let workspace = environment::work(&lab.store.root, "core");
            fs::write(workspace.join("new.json"), "[]")?;
            let command = command?["command"].as_str().unwrap().to_owned();
            let run = Command::new("/bin/sh")
                .arg("-c")
                .arg(&command)
                .current_dir(workspace)
                .output()?;
            ensure!(run.status.success(), "新文件无法运行");
            let output = String::from_utf8(run.stdout)?;
            assert_eq!(output.trim(), "连续 0");
            lab.emit(
                &job,
                json!({"type":"commandExecution","command":command,"status":"completed",
                "exitCode":0,"aggregatedOutput":output}),
            )?;
            assert_eq!(
                lab.store
                    .read(|db| one(db, "SELECT state FROM ability_calls", []))?["state"],
                "completed"
            );
        } else {
            assert_eq!(search["abilities"], json!([]));
            assert!(!lab.store.root.join("artifacts").exists());
        }
    }
    assert_eq!(source.active()?, [field(&pair, "ability_id")]);
    Ok(())
}

#[test]
fn selected_knowledge_must_predate_the_bound_version_and_match_its_record() -> Result<()> {
    let source = Lab::new()?;
    let early = source.next()?;
    let proof = source.candidate(&early, "知识来源")?;
    let memory=source.call(&early,"e0_memory_write",
        json!({"topic":"输入范围","scope":"顺序数据","text":"核对每个相邻项","verification":proof["verification"]}))?;
    let later = source.next()?;
    let freeze = |job: &Value| {
        e0d::study::execute(
            "freeze",
            &source.store.root,
            &json!({"task_id":job["id"],"memory_ids":[memory["id"]]}),
        )
    };
    assert!(freeze(&early).is_err());
    let frozen = freeze(&later)?;
    assert_eq!(frozen["knowledge"][0]["text"], "核对每个相邻项");
    assert!(!frozen.to_string().contains(field(&proof, "verification")));
    let dir = tempfile::tempdir_in("/tmp")?;
    let root = dir.path().join("new");
    e0d::study::execute(
        "prepare",
        &root,
        &json!({"frozen":frozen,"model":"test","effort":"low",
        "protected_roots":[dir.path(),source.store.root]}),
    )?;
    let lab = Lab {
        store: Store::create(&root)?,
        _dir: dir,
        goal: source.goal.clone(),
    };
    let job = lab.next()?;
    let found = lab.call(&job, "e0_memory_search", json!({"query":"输入范围"}))?;
    let current = &found["memories"][0]["id"];
    assert_ne!(current, &memory["id"]);
    let read = lab.call(&job, "e0_memory_read", json!({"id":current}))?;
    assert_eq!(read["text"], "核对每个相邻项");
    assert!(read["evidence"]["digest"].is_string());
    assert!(read["evidence"]["receipts"].is_null());
    source.store.write(|db| {
        db.execute("UPDATE goal_memory SET text='未核对的内容'", [])?;
        Ok(())
    })?;
    assert!(freeze(&later).is_err());
    Ok(())
}
