use super::*;
use crate::queue;
use std::sync::atomic::AtomicBool;
use tempfile::{TempDir, tempdir};

struct Lab {
    store: Store,
    source: PathBuf,
    _dir: Option<TempDir>,
}
// 只为在途旧运行的回归测试还原旧库起点，新问题一律由宿主建清单。
fn legacy_start(db: &Connection, root: &Path) -> Result<Option<Value>> {
    let Some(issue) = issue(db)? else {
        return Ok(None);
    };
    let key = id("IM");
    let issue_id = field(&issue, "id");
    let task = ingress::new_task(
        db,
        GOAL,
        "improvement",
        "",
        &format!("修复：{}", crate::problems::issue_title(&issue)),
    )?;
    let (group, member) =
        ensemble::improvement_group(db, root, &task, issue_id, ensemble::Improvement::Fix)?;
    let at = now();
    let manifest = supervise::manifest()?;
    db.execute("INSERT INTO improvement_runs(id,issue,stage,source_rev,goal_rev,initial_manifest,fix_group,fix_task,first_signal,signal_count,created_at,updated_at)
        VALUES(?,?,'preparing',?,?,?,?,?,?,?,?,?)",params![key,issue_id,issue["source_rev"].as_i64(),
        issue["goal_rev"].as_i64(),manifest.to_string(),group,task,issue["last_signal"].as_str(),issue["frequency"].as_i64(),at,at])?;
    db.execute("UPDATE problems SET state='fixing' WHERE id=?", [issue_id])?;
    event(
        db,
        "improvement.assigned",
        &task,
        "host",
        json!({"run":key,"issue":issue_id,"group_id":group,"worker":member,"signal":issue["last_signal"],"source_rev":issue["source_rev"]}),
    )?;
    Ok(Some(load(db, &key)?))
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
fn signal(db: &Connection, task: &str) -> Result<()> {
    let receipt = event(db, "receipt", task, "host", json!({}))?;
    crate::problems::collect(db, "regression", &receipt, 1, "follow")?;
    Ok(())
}
fn repro(dir: &Path) -> Result<()> {
    fs::create_dir_all(dir.join("e0d/tests"))?;
    fs::write(dir.join("e0d/tests/repro.rs"), "#[test]\nfn repro() {}\n")?;
    Ok(())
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
            for title in ["隔离测试一", "隔离测试二"] {
                let t = ingress::new_task(db, "", "human", "", title)?;
                signal(db, &t)?;
            }
            let view = summary(db)?;
            assert_eq!(view["problems"][0]["state"], "open");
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
            assert!(legacy_start(db,&store.root)?.is_none());
            approval::tests::sign_for_test(db,&store.root,&pending)?;
            Ok(())
        })?;
        assert!(needed(store)?);
        store.write(|db| legacy_start(db, &store.root))?;
        let row = store.read(run)?;
        let group = field(&row, "fix_group");
        environment::init(&environment::work(&store.root, group))?;
        store.write(|db| ensemble::prepared(db, &store.root, group))?;
        assert!(advance(store, &AtomicBool::new(false))?);
        store.read(run)
    }
}

#[test]
fn observation_wakes_only_after_the_whole_task_fails() -> Result<()> {
    let lab = Lab::new()?;
    lab.start()?;
    let store = &lab.store;
    let last = store.write(|db| {
        db.execute("UPDATE improvement_runs SET stage='observing',cleaned=1,since=(SELECT max(seq) FROM events)", [])?;
        let task = ingress::new_task(db, "", "human", "", "并行工作")?;
        let first = enqueue(db, &task, "re-1", "delegate", "先确认失败")?;
        let last = enqueue(db, &task, "co-1", "human", "等待交付")?;
        ensemble::capture(db, &store.root, &task)?;
        queue::claim(db, &first, false)?;
        let claim = queue::claim(db, &last, false)?;
        queue::fail_job(db, &first, "failed", "检查未通过")?;
        Ok(claim)
    })?;
    assert!(!needed(store)?);
    store.write(|db| {
        let job = field(&last, "job_id");
        let attempt = field(&last, "attempt_id");
        assert!(queue::returned(db, job, attempt, "已交付")?);
        assert!(queue::delivered(db, job, attempt)?);
        Ok(())
    })?;
    assert!(needed(store)?);
    Ok(())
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
    repro(&dir)?;
    let fixed = finish_repair(store)?;
    assert_eq!(fixed["stage"], "checking");
    assert_ne!(fixed["fix_group"], fixed["check_group"]);
    store.write(|db| {
        let goal = || one(db, "SELECT name FROM goals WHERE id='e0-self'", []);
        let name = |key: &str| {
            one(
                db,
                "SELECT name FROM groups WHERE id=?",
                [field(&fixed, key)],
            )
        };
        assert_eq!(goal()?["name"], "改进 e0");
        assert_eq!(name("fix_group")?["name"], "修复：跟进功能回归");
        assert_eq!(name("check_group")?["name"], "复跑：跟进功能回归");
        let rerun = || {
            one(
                db,
                "SELECT title FROM tasks WHERE id=?",
                [field(&fixed, "check_task")],
            )
        };
        assert_eq!(rerun()?["title"], "独立复跑：跟进功能回归");
        db.execute(
            "UPDATE tasks SET title='独立复跑 ' || ? WHERE id=?",
            params![field(&fixed, "issue"), field(&fixed, "check_task")],
        )?;
        // 旧库只升级自动生成的展示名，既有事件原封不动。
        db.execute("UPDATE goals SET name='原预设' WHERE id='e0-self'", [])?;
        db.execute(
            "UPDATE groups SET name='修复 · ' || ? WHERE id=?",
            params![field(&fixed, "issue"), field(&fixed, "fix_group")],
        )?;
        db.execute(
            "UPDATE groups SET name='独立验证 · ' || ? WHERE id=?",
            params![field(&fixed, "issue"), field(&fixed, "check_group")],
        )?;
        let before = query(db, "SELECT data FROM events ORDER BY seq", [])?;
        crate::problems::ensure_self_goal(db)?;
        crate::problems::ensure_self_goal(db)?;
        assert_eq!(rerun()?["title"], "独立复跑：跟进功能回归");
        assert_eq!(goal()?["name"], "改进 e0");
        assert_eq!(name("fix_group")?["name"], "修复：跟进功能回归");
        assert_eq!(name("check_group")?["name"], "复跑：跟进功能回归");
        assert_eq!(
            before,
            query(db, "SELECT data FROM events ORDER BY seq", [])?
        );
        Ok(())
    })?;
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
    lab.start()?;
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
        let t = ingress::new_task(db, "", "human", "", "同类任务")?;
        event(db, "task.claimed", &t, "host", json!({}))?;
        db.execute("UPDATE tasks SET state='done' WHERE id=?", [&t])?;
        rollout::observe(db)?;
        let item = run(db)?;
        assert_eq!(item["stage"], "observing");
        assert_eq!(parsed(field(&item, "baseline"))["succeeded"], 0);
        assert_eq!(parsed(field(&item, "comparison"))["succeeded"], 1);
        signal(db, &t)?;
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
        signal(db, field(&row, "fix_task"))?;
        assert!(legacy_start(db, &lab.store.root)?.is_none());
        let external = ingress::new_task(db, "", "human", "", "新回执")?;
        signal(db, &external)?;
        assert!(legacy_start(db, &lab.store.root)?.is_none());
        signal(db, &ingress::new_task(db, "", "human", "", "另一件事")?)?;
        assert!(legacy_start(db, &lab.store.root)?.is_some());
        Ok(())
    })?;
    Ok(())
}

#[test]
fn kernel_paths_are_protected_and_runtime_paths_are_not() {
    for path in [
        "e0d/src/kernel/approval/keys.rs",
        "e0d/src/kernel/improve/check.rs",
        "e0d/src/kernel/record.rs",
        "e0d/src/kernel/native_policy.rs",
        "e0d/src/kernel/sandbox/launch.c",
        "e0d/src/kernel/merge.rs",
        "e0d/src/kernel/merge/release.rs",
        "e0d/src/native/process/commands.rs",
        "e0d/src/problems.rs",
        "e0d/src/checklist/check.rs",
        "e0d/src/checklist/rules.rs",
        "e0d/src/checklist/review.rs",
        "e0d/src/checklist/preflight.rs",
        "e0d/src/kernel/sandbox/gui.sb",
        "e0d/src/native/transport.rs",
        "desktop/runtime/claude-tools.mjs",
        "desktop/runtime/relay/main.go",
        "desktop/runtime/Login.m",
        "desktop/runtime/Permissions.m",
        "desktop/scripts/build.mjs",
        "desktop/scripts/package.mjs",
        "e0d/src/kernel/codemode.rs",
        "e0d/src/lib.rs",
        "desktop/src/main.ts",
        "desktop/src/presence.ts",
        "desktop/src/renderer/approvals.tsx",
        "desktop/src/renderer/runtimes.ts",
    ] {
        assert!(source::sensitive(path), "未识别宿主内核 {path}");
    }
    for path in [
        "e0d/src/follow/parse.rs",
        "e0d/src/queue.rs",
        "e0d/src/native/process.rs",
        "e0d/src/ensemble/catalog.rs",
        "e0d/src/observer/mod.rs",
        "e0d/src/db.rs",
        "desktop/src/renderer/chat.tsx",
    ] {
        assert!(!source::sensitive(path), "误把群运行时当作内核 {path}");
    }
}

#[test]
fn disabling_a_runtime_restarts_repairs_only_through_the_improvement_queue() -> Result<()> {
    let lab = Lab::new()?;
    lab.store.write(|db| {
        let grant = json!({"roots":[],"runtimes":{"docker":true,"ios_simulator":false}});
        db.execute(
            "UPDATE goals SET grant_json=? WHERE id=?",
            params![grant.to_string(), GOAL],
        )?;
        Ok(())
    })?;
    let row = lab.start()?;
    let store = &lab.store;
    store.write(|db| {
        let rev: i64 = db.query_row("SELECT rev FROM goals WHERE id=?", [GOAL], |r| r.get(0))?;
        let job = one(db, "SELECT id FROM jobs WHERE kind='improve_fix'", [])?;
        let job = field(&job, "id");
        let claim = queue::claim(db, job, true)?;
        assert_eq!(parsed(field(&claim, "grants"))["runtimes"]["docker"], true);
        queue::begin(db, job, field(&claim, "attempt_id"))?;
        control::apply(
            db,
            &store.root,
            &json!({"action":"grant","id":GOAL,"rev":rev,"grant":{"roots":[],"runtimes":{"ios_simulator":false,"docker":false}}}),
        )?;
        assert_eq!(load(db, field(&row, "id"))?["stage"], "cancelled");
        assert!(!queue::current(db, job, field(&claim, "attempt_id"))?);
        assert_eq!(
            single(db, "SELECT count(*) FROM jobs WHERE kind='reconsider'")?,
            0
        );
        let retry = legacy_start(db, &store.root)?.context("未按新授权重新立项")?;
        assert_ne!(retry["fix_task"], row["fix_task"]);
        assert_eq!(retry["stage"], "preparing");
        assert_eq!(retry["issue"], row["issue"]);
        Ok(())
    })
}

#[test]
fn sandbox_build_script_is_frozen_before_replay() -> Result<()> {
    let lab = Lab::new()?;
    let row = lab.start()?;
    let dir = environment::work(&lab.store.root, field(&row, "fix_group"));
    fs::create_dir_all(dir.join("e0d/src/kernel/sandbox"))?;
    fs::write(dir.join("e0d/src/kernel/sandbox/build.rs"), "fn main() {}")?;
    repro(&dir)?;
    let failed = finish_repair(&lab.store)?;
    assert_eq!(failed["stage"], "failed");
    assert!(field(&failed, "reason").contains("构建脚本"));
    Ok(())
}

#[test]
fn a_fix_without_a_new_failing_case_is_not_accepted() -> Result<()> {
    let lab = Lab::new()?;
    let row = lab.start()?;
    let dir = environment::work(&lab.store.root, field(&row, "fix_group"));
    fs::write(dir.join("e0d/src/follow/parse.rs"), "没有复现用例的候选")?;
    let failed = finish_repair(&lab.store)?;
    assert_eq!(failed["stage"], "failed");
    assert!(field(&failed, "reason").contains("新增复现用例"));
    // 修复后的新证据也必须来自不同委托。
    lab.store.write(|db| {
        let external = ingress::new_task(db, "", "human", "", "新回执")?;
        let other = ingress::new_task(db, "", "human", "", "另一件事")?;
        for (task, expected) in [
            (&external, "unresolved"),
            (&external, "unresolved"),
            (&other, "open"),
        ] {
            signal(db, task)?;
            assert_eq!(
                one(db, "SELECT state FROM problems", [])?["state"],
                expected
            );
        }
        Ok(())
    })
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
