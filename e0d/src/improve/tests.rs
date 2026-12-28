use super::*;
use crate::queue;
use std::sync::atomic::AtomicBool;
use tempfile::{TempDir, tempdir};

struct Lab {
    store: Store,
    source: PathBuf,
    _dir: Option<TempDir>,
}
fn run(db: &Connection) -> Result<Value> {
    let row = one(
        db,
        "SELECT id FROM improvement_runs ORDER BY rowid DESC LIMIT 1",
        [],
    )?;
    load(db, field(&row, "id"))
}
fn single(db: &Connection, sql: &str) -> Result<i64> {
    Ok(db.query_row(sql, [], |r| r.get(0))?)
}
impl Lab {
    fn new() -> Result<Self> {
        let dir = tempdir()?;
        let source = dir.path().join("src");
        environment::init(&source)?;
        fs::create_dir_all(source.join("e0d/src/follow"))?;
        fs::create_dir_all(source.join("desktop"))?;
        fs::write(source.join("e0d/Cargo.toml"), "[package]")?;
        fs::write(source.join("desktop/package.json"), "{}")?;
        fs::write(source.join("e0d/src/follow/parse.rs"), "旧版")?;
        environment::commit(&source, "隔离测试原版")?;
        fs::write(source.join("e0d/src/follow/parse.rs"), "尚未提交的材料")?;
        Self::create(&dir.path().join("db"), source, Some(dir))
    }
    fn create(root: &Path, source: PathBuf, dir: Option<TempDir>) -> Result<Self> {
        let store = Store::create(root)?;
        store.write(|db| {
            ensemble::init(db, &store.root)?;
            crate::problems::ensure_self_goal(db)?;
            let t = ingress::new_task(db, "", "human", "", "隔离测试")?;
            observe_reminder(db, &t, "3分钟后提醒我隔离材料", Some(&json!({})))?;
            observe_reminder(db, &t, "3分钟后，提醒我隔离材料", None)?;
            let view = summary(db)?;
            assert_eq!(view["problems"][0]["state"], "open");
            assert!(!view.to_string().contains("隔离材料"));
            assert_eq!(view["runs"], json!([]));
            Ok(())
        })?;
        Ok(Self {
            store,
            source: source.canonicalize()?,
            _dir: dir,
        })
    }
    fn start(&self) -> Result<Value> {
        let store = &self.store;
        assert!(!needed(store)?);
        store.write(|db|{
            let input=json!({"kind":"source","value":{"directory":self.source},"reason":"只读原库后在工作副本修复","rev":1});
            let pending=approval::request(db,&store.root,"approval.propose",&input)?;
            assert_eq!(pending["pending"],true);
            assert!(next(db,&store.root)?.is_none());
            approval::tests::sign_for_test(db,&store.root,&pending)?;
            Ok(())
        })?;
        assert!(needed(store)?);
        assert!(!advance(store, &AtomicBool::new(false))?);
        let row = store.read(run)?;
        let group = field(&row, "fix_group");
        environment::init(&environment::work(&store.root, group))?;
        store.write(|db| ensemble::prepared(db, &store.root, group))?;
        assert!(advance(store, &AtomicBool::new(false))?);
        store.read(run)
    }
}

#[test]
fn source_needs_signature_then_two_groups_verify_an_immutable_commit() -> Result<()> {
    let lab = Lab::new()?;
    let row = lab.start()?;
    let store = &lab.store;
    assert_eq!(row["stage"], "fixing");
    let dir = environment::work(&store.root, field(&row, "fix_group"));
    let file = "e0d/src/follow/parse.rs";
    assert_eq!(fs::read_to_string(dir.join(file))?, "旧版");
    fs::write(dir.join(file), "候选")?;
    let fixed = finish_repair(store)?;
    assert_eq!(fixed["stage"], "checking");
    assert_ne!(fixed["fix_group"], fixed["check_group"]);
    store.read(|db|{
        assert_eq!(single(db,"SELECT count(*) FROM groups WHERE goal_id='e0-self' AND temporary=1 AND kind='work'")?,2);
        assert_eq!(single(db,"SELECT count(*) FROM improvement_checks")?,0);
        assert_eq!(single(db,"SELECT count(*) FROM release_permits")?,0);
        assert_eq!(single(db,"SELECT count(*) FROM goal_memory")?,0);
        Ok(())
    })?;
    fs::write(dir.join(file), "复跑前调包")?;
    let restore = tempdir()?;
    source::restore(&store.root, field(&fixed, "commit_id"), restore.path())?;
    assert_eq!(fs::read_to_string(restore.path().join(file))?, "候选");
    assert_eq!(fs::read_to_string(lab.source.join(file))?, "尚未提交的材料");
    Ok(())
}

#[test]
fn revocation_stops_work_and_a_new_signal_measures_recurrence() -> Result<()> {
    let lab = Lab::new()?;
    let old = lab.start()?;
    let store = &lab.store;
    store.write(|db| {
        let revoke = json!({"kind":"source","rev":2,"reason":"撤销","value":{"directory":""}});
        assert_eq!(
            approval::request(db, &store.root, "approval.propose", &revoke)?["applied"],
            true
        );
        assert!(current(db, &old).is_err());
        assert_eq!(
            single(db, "SELECT count(*) FROM jobs WHERE state='queued'")?,
            0
        );
        assert_eq!(run(db)?["stage"], "cancelled");
        assert_eq!(
            single(
                db,
                "SELECT count(*) FROM group_lifecycle WHERE close_requested=1"
            )?,
            1
        );
        Ok(())
    })?;
    let lab = Lab::new()?;
    let row = lab.start()?;
    let store = &lab.store;
    store.write(|db| {
        let manifest = supervise::manifest()?;
        db.execute(
            "UPDATE improvement_runs SET stage='installing',candidate=?",
            [manifest.to_string()],
        )?;
        let receipt = event(db, "version.loaded", "", "host", json!({"isolated":true}))?;
        loaded(db, &manifest, "confirmed", &receipt)?;
        assert_eq!(run(db)?["stage"], "observing");
        let t = field(&row, "fix_task");
        observe_reminder(db, t, "2分钟后，提醒我样本", Some(&json!({})))?;
        rollout::observe(db)?;
        let item = run(db)?;
        assert_eq!(item["stage"], "observing");
        assert_eq!(parsed(field(&item, "baseline"))["succeeded"], 0);
        assert_eq!(parsed(field(&item, "comparison"))["succeeded"], 1);
        observe_reminder(db, t, "2分钟后，提醒我样本", None)?;
        rollout::observe(db)?;
        assert_eq!(run(db)?["stage"], "rebuilding");
        assert_eq!(
            single(
                db,
                "SELECT count(*) FROM events WHERE kind='improvement.regressed'"
            )?,
            1
        );
        Ok(())
    })
}

fn finish_repair(store: &Store) -> Result<Value> {
    let task = store.write(|db| {
        let job = one(db, "SELECT id FROM jobs WHERE kind='improve_fix'", [])?;
        let job = field(&job, "id");
        let claim = queue::claim(db, job, true)?;
        let attempt = field(&claim, "attempt_id");
        let scope = parsed(field(&claim, "grants"));
        assert_eq!(scope["network"], false);
        assert_eq!(scope["roots"], json!([]));
        queue::begin(db, job, attempt)?;
        queue::returned(db, job, attempt, "我声称已经复跑")?;
        assert!(!ensemble::finish(db, &store.root, job, "我声称已经复跑")?);
        queue::delivered(db, job, attempt)?;
        one(db, "SELECT * FROM tasks WHERE id=?", [field(&claim, "id")])
    })?;
    environment::cleanup(store, &task)?;
    assert!(advance(store, &AtomicBool::new(false))?);
    let fixed = store.read(run)?;
    Ok(fixed)
}

// 单独的签名应用演练入口。只替代人类签名、模型回合和复发信号。此代码不会编入 e0d。
#[test]
#[ignore = "由 verify-improvement.mjs 在临时应用和全新测试库内调用"]
fn offline_improvement_fixture() -> Result<()> {
    let scratch = PathBuf::from(std::env::var("E0_IMPROVE_FIXTURE")?).canonicalize()?;
    ensure!(
        scratch.parent() == Some(Path::new("/private/tmp"))
            && scratch
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("e0-improve-"),
        "只允许隔离库"
    );
    let root = scratch.join("state");
    let manifest = supervise::inspect_candidate(&scratch.join("test.app"))?;
    if root.exists() {
        ensure!(
            root.canonicalize()? == root
                && !root.join("instance.json").exists()
                && !root.join("upgrade.json").exists(),
            "仅可注入已停机的临时库"
        );
        let store = Store::create(&root)?;
        return store.write(|db| {
            let row = run(db)?;
            ensure!(
                row["stage"] == "observing" && parsed(field(&row, "candidate")) == manifest,
                "未加载预期候选"
            );
            let t = ingress::new_task(db, "", "human", "", "模拟同类复发")?;
            observe_reminder(db, &t, "5分钟后，提醒我模拟复发", None)?;
            db.execute("UPDATE tasks SET state='done' WHERE id=?", [t])?;
            Ok(())
        });
    }
    let source = PathBuf::from(std::env::var("E0_IMPROVE_SOURCE")?).canonicalize()?;
    ensure!(
        source.starts_with("/private/tmp") && source::digest(&source)? == manifest["source_hash"],
        "测试基版来源不一致"
    );
    let lab = Lab::create(&root, source, None)?;
    let row = lab.start()?;
    let store = &lab.store;
    let work = environment::work(&root, field(&row, "fix_group"));
    ensure!(
        source::digest(&work)? == manifest["source_hash"],
        "未固定测试基版"
    );
    let parse = work.join("e0d/src/follow/parse.rs");
    let current = include_str!("../follow/parse.rs");
    ensure!(
        current.replace(r"(?:[，,]\s*)?", "") == fs::read_to_string(&parse)?,
        "非预期的隔离回归样本"
    );
    fs::write(parse, current)?;
    let fixed = finish_repair(store)?;
    assert_eq!(fixed["stage"], "checking");
    store.write(|db| {
        db.execute(
            "UPDATE improvement_runs SET initial_manifest=? WHERE id=?",
            params![manifest.to_string(), field(&fixed, "id")],
        )?;
        db.execute("UPDATE tasks SET state='done' WHERE origin='human'", [])?;
        Ok(())
    })
}

#[test]
fn failed_work_is_reopened_by_new_evidence_and_not_by_itself() -> Result<()> {
    let lab = Lab::new()?;
    let row = lab.start()?;
    lab.store.write(|db| {
        invalidate(db, &row, "failed", "模拟独立复跑失败")?;
        assert_eq!(
            single(
                db,
                "SELECT count(*) FROM events WHERE kind='task.stopped' AND member_id='host'"
            )?,
            1
        );
        observe_reminder(db, field(&row, "fix_task"), "2分钟后，提醒我复发", None)?;
        assert!(next(db, &lab.store.root)?.is_none());
        let external = ingress::new_task(db, "", "human", "", "新回执")?;
        observe_reminder(db, &external, "2分钟后，提醒我复发", None)?;
        assert!(next(db, &lab.store.root)?.is_some());
        Ok(())
    })?;
    Ok(())
}

#[test]
fn protected_entry_points_follow_their_modules() {
    for path in [
        "e0d/src/approval/keys.rs",
        "e0d/src/queue.rs",
        "e0d/src/ensemble/board/access.rs",
        "desktop/src/renderer/approvals.tsx",
        "desktop/src/renderer/config.tsx",
        "desktop/src/renderer/profile.tsx",
        "desktop/src/renderer/model.tsx",
        "desktop/src/renderer/work.tsx",
        "desktop/src/renderer/improvement.tsx",
        "desktop/src/renderer/observe-search.tsx",
        "desktop/src/renderer/far.tsx",
        "e0d/src/view/collaboration.rs",
        "e0d/src/improve/check.rs",
    ] {
        assert!(source::sensitive(path), "未识别受保护的入口 {path}");
    }
    assert!(!source::sensitive("e0d/src/follow/parse.rs"));
    assert!(!source::sensitive("desktop/src/renderer/spec.tsx"));
}

#[test]
fn handoff_rechecks_scope_and_goal_while_draining() -> Result<()> {
    let lab = Lab::new()?;
    let row = lab.start()?;
    let store = &lab.store;
    store.write(|db| {
        let before = json!({"build":build()});
        let candidate = json!({"build":"independent"});
        let key = field(&row, "id");
        approval::permit(db, &candidate, key)?;
        assert!(approval::check_release(db, &before, &candidate).is_err());
        db.execute(
            "UPDATE improvement_runs SET stage='installing' WHERE id=?",
            [key],
        )?;
        approval::check_release(db, &before, &candidate)?;
        db.execute("UPDATE goals SET state='paused' WHERE id='e0-self'", [])?;
        assert!(approval::check_release(db, &before, &candidate).is_err());
        db.execute("UPDATE goals SET state='active' WHERE id='e0-self'", [])?;
        let revoke = json!({"kind":"source","rev":2,"reason":"撤销","value":{"directory":""}});
        approval::request(db, &store.root, "approval.propose", &revoke)?;
        assert_eq!(run(db)?["stage"], "cancelled");
        assert!(approval::check_release(db, &before, &candidate).is_err());
        assert_eq!(single(db, "SELECT count(*) FROM release_permits")?, 0);
        Ok(())
    })
}
