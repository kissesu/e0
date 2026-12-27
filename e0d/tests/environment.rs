use anyhow::{Result, ensure};
use e0d::{db::*, environment::*, ingress};
use rusqlite::params;
use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    process::Command,
};

fn git(repo: &Path, args: &[&str]) -> Result<String> {
    let out = Command::new("/usr/bin/git")
        .current_dir(repo)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", "/var/empty")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args([
            "-c",
            "user.name=测试",
            "-c",
            "user.email=test@e0.invalid",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(args)
        .output()?;
    ensure!(
        out.status.success(),
        "Git 验收命令失败：{}",
        String::from_utf8(out.stderr)?
    );
    Ok(String::from_utf8(out.stdout)?.trim_end().to_owned())
}

struct Lab {
    _tmp: tempfile::TempDir,
    store: Store,
    repo: PathBuf,
}
impl Lab {
    fn new() -> Result<Self> {
        let tmp = tempfile::Builder::new().prefix("e0 工作树 ").tempdir()?;
        let store = Store::create(tmp.path())?;
        store.write(|db| e0d::ensemble::init(db, &store.root))?;
        let repo = work(&store.root, "core");
        init(&repo)?;
        Ok(Self {
            _tmp: tmp,
            store,
            repo,
        })
    }

    fn task(&self, key: &str) -> Result<Value> {
        self.store
            .read(|db| one(db, "SELECT * FROM tasks WHERE id=?", [key]))
    }

    fn begin(&self, trial: bool) -> Result<Value> {
        let key = self.store.write(|db| {
            let task = ingress::send(
                db,
                &json!({"request_id":id("req"),"text":"核对独立候选","media":[],"project_id":""}),
            )?;
            let key = field(&task, "task_id");
            db.execute(
                "UPDATE tasks SET state='running',member_id='en-1',worktree=? WHERE id=?",
                params![if trial { key } else { "" }, key],
            )?;
            db.execute(
                "UPDATE jobs SET state='done',member_id='en-1' WHERE task_id=?",
                [key],
            )?;
            Ok(key.to_owned())
        })?;
        let task = self.task(&key)?;
        let (_, draft) = prepare(&self.store.root, &task, "en-1")?;
        fs::write(draft.join("过程"), "草稿")?;
        Ok(task)
    }

    fn approval(&self, t: &Value, case: &str, artifact: &str) -> Result<()> {
        let key = field(t, "id");
        self.store.write(|db|{
            let request=id("R");
            let attempt=id("AT");
            let hash=tree_digest(db,&self.store.root,key)?;
            let rev=t["rev"].as_i64().unwrap();
            let mut basis=json!({"rev":rev,"tree_hash":hash});
            if !artifact.is_empty(){
                let old=one(db,"SELECT id,hash FROM artifacts WHERE id=?",[artifact])?;
                basis["candidate"]=old;
                db.execute("UPDATE artifacts SET status='已验证' WHERE id=?",[artifact])?;
            }
            event(db,"verification.requested",key,"en-1",json!({"request":request,"verifier":"ve-1","basis":basis}))?;
            let proof=event(db,"receipt",key,if case=="member"{"en-1"}else{"ve-1"},
                json!({"attempt_id":if case=="attempt"{"earlier"}else{attempt.as_str()},"stage":"completed",
                    "item":{"type":"commandExecution","exitCode":if case=="exit"{1}else{0},"command":"比较两个候选"}}))?;
            let mut data=json!({"rev":if case=="revision"{rev-1}else{rev},"request":request,"attempt_id":attempt,
                "tree_hash":hash,"current_hash":hash,"stale":case=="stale","verdict":"supported",
                "receipts":[{"id":proof}]});
            if case=="missing"{data["receipts"]=json!([])}
            if !artifact.is_empty(){data["candidate"]=basis["candidate"].clone()}
            event(db,"verification.submitted",key,"ve-1",data.clone())?;
            if case=="later"{
                data["verdict"]=json!("contradicted");
                event(db,"verification.submitted",key,"ve-1",data)?;
            }
            Ok(())
        })
    }
    fn artifact(&self, t: &Value, path: &str) -> Result<String> {
        self.store.write(|db| {
            let job = one(db, "SELECT id FROM jobs WHERE task_id=?", [field(t, "id")])?;
            artifact(db, &self.store.root, field(&job, "id"), path, "可复核成果")
        })
    }

    fn terminal(&self, t: &Value, state: &str) -> Result<Value> {
        let key = field(t, "id");
        self.store.write(|db| {
            db.execute("UPDATE jobs SET state='done' WHERE task_id=?", [key])?;
            db.execute("UPDATE tasks SET state=? WHERE id=?", params![state, key])?;
            Ok(())
        })?;
        self.task(key)
    }
    fn release(&self, t: &Value, state: &str) -> Result<Value> {
        let terminal = self.terminal(t, state)?;
        cleanup(&self.store, &terminal)?;
        let key = field(t, "id");
        assert!(!self.store.root.join("drafts").join(key).exists());
        if !field(t, "worktree").is_empty() {
            assert!(!candidate(&self.store.root, t).exists());
            let refs = git(&self.repo, &["for-each-ref", "--format=%(refname)"])?;
            assert!(!refs.contains(key));
            assert!(!git(&self.repo, &["worktree", "list", "--porcelain"])?.contains(key));
        }
        self.task(key)
    }
    fn events(&self, t: &Value, kind: &str) -> Result<Vec<Value>> {
        let rows = self.store.read(|db| {
            query(
                db,
                "SELECT data FROM events WHERE task_id=? AND kind=? ORDER BY seq",
                params![field(t, "id"), kind],
            )
        })?;
        Ok(rows.iter().map(|r| parsed(field(r, "data"))).collect())
    }
}

#[test]
fn verified_tree_and_artifact_survive_cleanup() -> Result<()> {
    let lab = Lab::new()?;
    let task = lab.begin(true)?;
    let folder = candidate(&lab.store.root, &task);
    fs::write(folder.join("结果.txt"), "独立复现\n")?;
    let artifact = lab.artifact(&task, "结果.txt")?;
    // 即使成员已在自己的分支提交，最后一次未暂存差异为空也不能漏掉候选。
    git(&folder, &["add", "-A"])?;
    git(&folder, &["commit", "-qm", "提交候选"])?;
    let (_, draft) = prepare(&lab.store.root, &task, "ve-1")?;
    fs::write(draft.join("核对"), "临时结果")?;
    lab.approval(&task, "current", &artifact)?;
    let done = lab.release(&task, "done")?;
    assert_eq!(done["cleaned"], 1);
    cleanup(&lab.store, &done)?;
    assert_eq!(lab.events(&task, "resources.cleaned")?.len(), 1);
    assert!(lab.events(&task, "resources.cleaned")?[0]["merged"] == true);
    assert_eq!(fs::read_to_string(lab.repo.join("结果.txt"))?, "独立复现\n");
    let saved = lab
        .store
        .read(|db| one(db, "SELECT path,hash FROM artifacts WHERE id=?", [artifact]))?;
    assert_eq!(digest(Path::new(field(&saved, "path")))?, saved["hash"]);
    assert_eq!(fs::read_to_string(field(&saved, "path"))?, "独立复现\n");
    Ok(())
}

#[test]
fn stale_foreign_and_failed_evidence_never_merge() -> Result<()> {
    let lab = Lab::new()?;
    for case in [
        "missing",
        "member",
        "attempt",
        "exit",
        "revision",
        "stale",
        "later",
        "drift",
        "stopped",
        "unknown",
        "changed-artifact",
    ] {
        let t = lab.begin(true)?;
        let f = candidate(&lab.store.root, &t).join("候选");
        fs::write(&f, case)?;
        let artifact = lab.artifact(&t, "候选")?;
        lab.approval(&t, case, &artifact)?;
        if case == "drift" {
            fs::write(&f, "后续修改")?
        }
        if case == "changed-artifact" {
            let saved = lab
                .store
                .read(|db| one(db, "SELECT path FROM artifacts WHERE id=?", [&artifact]))?;
            fs::write(field(&saved, "path"), "其他内容")?;
        }
        let row = lab.release(
            &t,
            if matches!(case, "stopped" | "unknown") {
                case
            } else {
                "done"
            },
        )?;
        assert_eq!(row["cleaned"], 1, "{case}");
        assert!(!lab.repo.join("候选").exists(), "{case} 不应合入");
        let diffs = lab.events(&t, "worktree.diff")?;
        assert_eq!(diffs.len(), 1);
        assert_eq!(diffs[0]["sha256"], sha(field(&diffs[0], "diff")));
        assert!(!field(&diffs[0], "reason").is_empty());
        assert_eq!(lab.events(&t, "resources.cleaned")?[0]["merged"], false);
    }
    Ok(())
}

#[test]
fn concurrent_integrations_require_a_new_verification() -> Result<()> {
    let lab = Lab::new()?;
    let seed = lab.begin(false)?;
    let file = lab.repo.join("选择.txt");
    fs::write(&file, "初始\n")?;
    lab.release(&seed, "done")?;
    let first = lab.begin(true)?;
    let second = lab.begin(true)?;
    for (t, body) in [(&first, "方向一\n"), (&second, "方向二\n")] {
        fs::write(candidate(&lab.store.root, t).join("选择.txt"), body)?;
        lab.approval(t, "current", "")?;
    }
    lab.release(&first, "done")?;
    assert_eq!(fs::read_to_string(&file)?, "方向一\n");
    let queued = lab.release(&second, "done")?;
    assert_eq!(queued["rev"], 2);
    assert_eq!(queued["state"], "queued");
    assert_eq!(queued["member_id"], "en-1");
    assert_eq!(fs::read_to_string(&file)?, "方向一\n");
    let (folder, _) = prepare(&lab.store.root, &queued, "en-1")?;
    let conflict = fs::read_to_string(folder.join("选择.txt"))?;
    assert!(
        conflict.contains("<<<<<<<") && conflict.contains("方向一") && conflict.contains("方向二"),
        "整合时须保留两份变更"
    );
    fs::write(folder.join("选择.txt"), "整合后\n")?;
    lab.approval(&queued, "current", "")?;
    let done = lab.release(&queued, "done")?;
    assert_eq!(done["cleaned"], 1);
    assert_eq!(fs::read_to_string(file)?, "整合后\n");
    assert_eq!(lab.events(&queued, "worktree.integration")?.len(), 1);
    assert_eq!(fs::read_dir(lab.store.root.join("trees"))?.count(), 0);
    Ok(())
}

#[test]
fn boundaries_and_old_cleanup_do_not_destroy_active_data() -> Result<()> {
    let lab = Lab::new()?;
    let t = lab.begin(true)?;
    let folder = candidate(&lab.store.root, &t);
    let private = lab.store.root.join("e0.sqlite");
    symlink(&private, folder.join("链接"))?;
    assert!(lab.artifact(&t, "链接").is_err());
    assert!(lab.artifact(&t, "../../e0.sqlite").is_err());
    assert!(lab.artifact(&t, ".git").is_err());
    assert!(prepare(&lab.store.root, &t, "../越界").is_err());
    let old = lab.terminal(&t, "done")?;
    lab.store.write(|db| {
        db.execute(
            "UPDATE tasks SET rev=rev+1,state='running' WHERE id=?",
            [field(&t, "id")],
        )?;
        Ok(())
    })?;
    cleanup(&lab.store, &old)?;
    assert!(folder.exists() && private.is_file());
    fs::remove_file(folder.join("链接"))?;
    let row = lab.task(field(&t, "id"))?;
    let payload = "大".repeat(30000);
    fs::write(folder.join("未采用"), payload)?;
    lab.release(&row, "failed")?;
    let diff = lab.events(&row, "worktree.diff")?[0].clone();
    assert_eq!(diff["diff"]["truncated"], true);
    assert_eq!(diff["sha256"], diff["diff"]["sha256"]);
    Ok(())
}

#[test]
fn changed_shared_files_are_preserved_and_rechecked() -> Result<()> {
    let lab = Lab::new()?;
    let original = lab.begin(true)?;
    fs::write(
        candidate(&lab.store.root, &original).join("实现"),
        "由工程师完成",
    )?;
    lab.approval(&original, "current", "")?;
    fs::write(lab.repo.join("手工调整"), "人类已接手此处")?;
    let queued = lab.release(&original, "done")?;
    assert_eq!(queued["state"], "queued");
    assert_eq!(lab.events(&queued, "worktree.checkpoint")?.len(), 1);
    assert!(!lab.repo.join("实现").exists());
    let (path, _) = prepare(&lab.store.root, &queued, "en-1")?;
    assert_eq!(fs::read_to_string(path.join("手工调整"))?, "人类已接手此处");
    assert_eq!(fs::read_to_string(path.join("实现"))?, "由工程师完成");
    lab.approval(&queued, "current", "")?;
    lab.release(&queued, "done")?;
    assert_eq!(lab.events(&queued, "worktree.integration")?.len(), 1);
    assert_eq!(lab.events(&queued, "worktree.merged")?.len(), 1);
    assert_eq!(
        fs::read_to_string(lab.repo.join("手工调整"))?,
        "人类已接手此处"
    );
    assert_eq!(fs::read_to_string(lab.repo.join("实现"))?, "由工程师完成");
    Ok(())
}

#[test]
fn invalidated_goals_and_termination_prevent_installation() -> Result<()> {
    let lab = Lab::new()?;
    for case in ["goal", "terminated", "paused"] {
        let original = lab.begin(true)?;
        let key = field(&original, "id");
        let project = id("P");
        lab.store.write(|db|{
            let state=if case=="goal"{"active"}else{case};
            db.execute("INSERT INTO projects(id,name,state,goal,goal_rev,grant_json,origin_id,created_at,updated_at)
                VALUES(?,'共同项目',?,'核对候选',?,'{}','起点',1,1)",params![project,state,if case=="goal"{2}else{1}])?;
            db.execute("UPDATE tasks SET project_id=?,goal_rev=1 WHERE id=?",params![project,key])?;
            Ok(())
        })?;
        fs::write(
            candidate(&lab.store.root, &original).join("不应采用"),
            "本次候选",
        )?;
        lab.approval(&original, "current", "")?;
        let end = lab.release(&original, "done")?;
        assert!(!lab.repo.join("不应采用").exists());
        if case == "paused" {
            assert_eq!(end["state"], "queued");
            lab.store.write(|db| {
                e0d::control::stop(db, key, "终止")?;
                Ok(())
            })?;
            let stopped = lab.task(key)?;
            cleanup(&lab.store, &stopped)?;
            assert_eq!(fs::read_dir(lab.store.root.join("trees"))?.count(), 0);
        } else {
            assert_eq!(end["state"], "done");
            assert_eq!(end["cleaned"], 1);
            assert_eq!(lab.events(&original, "worktree.integration")?.len(), 0);
        }
    }
    Ok(())
}

#[test]
fn recovery_after_merge_releases_references_without_repeating_effects() -> Result<()> {
    let lab = Lab::new()?;
    let task = lab.begin(true)?;
    let key = field(&task, "id");
    let folder = candidate(&lab.store.root, &task);
    fs::write(folder.join("已完成"), "不会重复")?;
    lab.approval(&task, "current", "")?;
    let terminal = lab.terminal(&task, "done")?;
    git(&folder, &["add", "-A"])?;
    git(&folder, &["commit", "-qm", "已复核"])?;
    let tip = git(&folder, &["rev-parse", "HEAD"])?;
    git(&lab.repo, &["merge", "--ff-only", &tip])?;
    // 进程在合入后、释放前中断。
    cleanup(&lab.store, &terminal)?;
    assert_eq!(git(&lab.repo, &["rev-parse", "HEAD"])?, tip);
    assert_eq!(lab.events(&task, "worktree.merged")?.len(), 1);
    assert!(!folder.exists());
    assert!(!git(&lab.repo, &["for-each-ref", "--format=%(refname)"])?.contains(key));
    assert_eq!(fs::read_to_string(lab.repo.join("已完成"))?, "不会重复");
    Ok(())
}

#[test]
fn host_git_ignores_hooks_and_rejects_caller_defined_filters() -> Result<()> {
    let lab = Lab::new()?;
    let t = lab.begin(false)?;
    let hook = lab.repo.join(".git/hooks/pre-commit");
    fs::create_dir_all(hook.parent().unwrap())?;
    fs::write(&hook, "#!/bin/sh\nexit 42\n")?;
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(hook, fs::Permissions::from_mode(0o700))?;
    fs::write(lab.repo.join("工作"), "初始结果")?;
    lab.release(&t, "done")?;
    let second = lab.begin(false)?;
    let end = lab.terminal(&second, "done")?;
    git(
        &lab.repo,
        &["config", "filter.local.clean", "touch 不可执行"],
    )?;
    fs::write(lab.repo.join(".gitattributes"), "工作 filter=local\n")?;
    assert!(cleanup(&lab.store, &end).is_err());
    assert!(!lab.repo.join("不可执行").exists());
    git(&lab.repo, &["config", "--unset", "filter.local.clean"])?;
    cleanup(&lab.store, &end)?;
    Ok(())
}

#[test]
fn reopening_an_unretired_branch_preserves_its_candidate_and_releases_the_original_refs()
-> Result<()> {
    let lab = Lab::new()?;
    let t = lab.begin(true)?;
    let id = field(&t, "id");
    let file = candidate(&lab.store.root, &t).join("现有候选");
    fs::write(&file, "保留核对依据")?;
    let old = lab.terminal(&t, "done")?;
    lab.store
        .write(|db| e0d::control::reopen(db, id, "en-1", "原结果有反例"))?;
    let next = lab.task(id)?;
    assert_eq!(next["worktree"], id);
    cleanup(&lab.store, &old)?;
    prepare(&lab.store.root, &next, "en-1")?;
    assert_eq!(fs::read_to_string(&file)?, "保留核对依据");
    let retired = lab.release(&next, "failed")?;
    assert_eq!(retired["cleaned"], 1);
    assert_eq!(lab.events(&next, "worktree.diff")?.len(), 1);
    Ok(())
}

#[test]
fn parallel_repair_is_isolated_from_shared_writes_despite_previous_attempts() -> Result<()> {
    let lab = Lab::new()?;
    let t = lab.begin(false)?;
    let key = field(&t, "id");
    lab.release(&t, "failed")?;
    let other = lab.begin(false)?;
    lab.store.write(|db|{
        db.execute("INSERT INTO attempts(id,job_id,task_id,member_id,rev,created_at,state,provider,model,effort,build)
         SELECT 'prior',id,task_id,member_id,rev,created_at,'failed','codex','','low','offline' FROM jobs WHERE task_id=?",[key])?;
        e0d::control::reopen(db,key,"co-1","重新核对")?;
        isolate_parallel(db,key)
    })?;
    let next = lab.task(key)?;
    assert_eq!(next["worktree"], key);
    prepare(&lab.store.root, &next, "en-1")?;
    let trial = candidate(&lab.store.root, &next);
    fs::write(trial.join("修订中"), "独立")?;
    assert!(!lab.repo.join("修订中").exists());
    lab.release(&next, "failed")?;
    lab.release(&other, "done")?;
    Ok(())
}
