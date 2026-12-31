use super::*;
use crate::{ensemble, ingress, view};
use std::path::PathBuf;

struct Lab {
    _dir: TempDir,
    store: Store,
    repo: PathBuf,
}
impl Lab {
    fn new() -> Result<Self> {
        let dir = tempfile::tempdir()?;
        let store = Store::create(&dir.path().join("host"))?;
        let repo = dir.path().canonicalize()?.join("project");
        environment::init(&repo)?;
        fs::write(repo.join("界面.txt"), "基线")?;
        environment::commit(&repo, "主线")?;
        environment::git(&repo, &["switch", "-c", "other"])?;
        fs::write(repo.join("界面.txt"), "个人改动")?;
        environment::commit(&repo, "非主线")?;
        fs::write(repo.join("未提交.txt"), "保留")?;
        store.write(|db| {
            ensemble::init(db, &store.root)?;
            crate::problems::ensure_self_goal(db)?;
            db.execute(
                "UPDATE settings SET default_grant=?",
                [json!({"roots":[repo]}).to_string()],
            )?;
            Ok(())
        })?;
        Ok(Self {
            _dir: dir,
            store,
            repo,
        })
    }
    fn send(&self, text: &str) -> Result<Value> {
        let m = self
            .store
            .write(|db| ingress::send(db, &json!({"text":text})))?;
        self.claim(field(&m, "task_id"), "human")
    }
    fn claim(&self, task: &str, kind: &str) -> Result<Value> {
        self.store.write(|db| {
            let job:String=db.query_row("SELECT id FROM jobs WHERE task_id=? AND kind=? AND state='queued' ORDER BY rowid LIMIT 1",
                params![task,kind],|r|r.get(0)).with_context(||format!("缺少 {kind} 回合"))?;
            ensemble::capture(db,&self.store.root,task)?;
            let mut claim=queue::claim(db,&job,false)?;
            claim["context"]=ensemble::context(db,&job)?.into();
            queue::begin(db,&job,field(&claim,"attempt_id"))?;
            Ok(claim)
        })
    }
    fn call(&self, j: &Value, name: &str, args: Value) -> Result<Value> {
        let job = field(j, "job_id");
        ensemble::prepare_call(&self.store, job, &id("CALL"), name, &args)?.write(
            |_| Ok(()),
            |db, result| {
                if result["end_turn"] == true {
                    yield_turn(db, job, field(j, "attempt_id"))?;
                }
                Ok(())
            },
            || false,
        )
    }
    fn list(&self, j: &Value) -> Result<Value> {
        self.store
            .read(|db| view::read(db, &json!({"kind":"checklist","task_id":j["id"]})))
    }
    fn finish(&self, j: &Value, text: &str) -> Result<Option<String>> {
        let job = field(j, "job_id");
        let attempt = field(j, "attempt_id");
        assert!(queue::return_native(&self.store, j, text)?);
        self.store.write(|db| {
            let reply = if ensemble::finish(db, &self.store.root, job, text)? {
                Some(message(
                    db,
                    field(j, "id"),
                    field(j, "worker"),
                    "answer",
                    text,
                    json!({}),
                )?)
            } else {
                None
            };
            assert!(queue::delivered(db, job, attempt)?);
            Ok(reply)
        })
    }
    fn count(&self, sql: &str) -> Result<i64> {
        self.store
            .read(|db| Ok(db.query_row(sql, [], |r| r.get(0))?))
    }
}

#[test]
fn question_needs_a_sent_reply_and_can_be_promoted_once() -> Result<()> {
    let lab = Lab::new()?;
    let co = lab.send("布局可以改吗")?;
    let task = field(&co, "id");
    let list = lab.list(&co)?;
    assert_eq!(list["mode"], "question");
    assert_eq!(list["groups"][2]["total"], 1);
    assert_eq!(lab.count("SELECT count(*) FROM work_items")?, 1);
    let reply = lab.finish(&co, "可以")?.unwrap();
    assert_eq!(lab.list(&co)?["state"], "done");
    let input = json!({"action":"require_work","id":reply});
    for _ in 0..2 {
        lab.store
            .write(|db| control::apply(db, &lab.store.root, &input))?;
    }
    assert_eq!(
        lab.count("SELECT count(*) FROM jobs WHERE kind='work_plan'")?,
        1
    );
    assert_eq!(lab.list(&co)?["mode"], "planning");
    assert_eq!(lab.list(&co)?["groups"][2]["done"], 0);
    let plan = lab.claim(task, "work_plan")?;
    lab.call(
        &plan,
        "e0_work_start",
        json!({"project":"资料","items":["整理材料"]}),
    )?;
    assert_eq!(lab.list(&co)?["groups"][0]["total"], 1);
    Ok(())
}

#[test]
fn dispatch_requires_a_real_unclaimed_item_and_rolls_back_files() -> Result<()> {
    let lab = Lab::new()?;
    let co = lab.send("修正界面")?;
    let send = json!({"member":"en-1","text":"修布局"});
    assert!(lab.call(&co, "e0_task_delegate", send.clone()).is_err());
    assert!(
        lab.call(
            &co,
            "e0_task_delegate",
            json!({"member":"en-1","text":"修","item_id":"WI-invalid"})
        )
        .is_err()
    );
    assert!(
        lab.call(
            &co,
            "e0_group_create",
            json!({"mission":"修","name":"临时","work_scope":"工作","exit_when":"交回"})
        )
        .is_err()
    );
    let start = json!({"project":lab.repo,"fix":true,"items":["修布局"]});
    assert!(
        lab.call(
            &co,
            "e0_work_start",
            json!({"project":"/","items":["越权"]})
        )
        .is_err()
    );
    let call = ensemble::prepare_call(
        &lab.store,
        field(&co, "job_id"),
        "a",
        "e0_work_start",
        &start,
    )?;
    assert!(
        call.write(|_| Ok(()), |_, _| anyhow::bail!("回执落库失败"), || false)
            .is_err()
    );
    assert_eq!(lab.list(&co)?["mode"], "question");
    assert_eq!(fs::read_dir(lab.store.root.join("trees"))?.count(), 0);
    let started = ensemble::prepare_call(
        &lab.store,
        field(&co, "job_id"),
        "a",
        "e0_work_start",
        &start,
    )?
    .run()?;
    assert_eq!(
        started,
        ensemble::prepare_call(
            &lab.store,
            field(&co, "job_id"),
            "a",
            "e0_work_start",
            &start
        )?
        .run()?
    );
    let item = &started["items"][0]["item_id"];
    let other = lab.send("另一件事")?;
    let mut assign = send;
    assign["item_id"] = item.clone();
    assert!(
        lab.call(&other, "e0_task_delegate", assign.clone())
            .is_err()
    );
    let first = ensemble::prepare_call(
        &lab.store,
        field(&co, "job_id"),
        "d",
        "e0_task_delegate",
        &assign,
    )?
    .run()?;
    assign["member"] = json!("re-1");
    assert!(
        lab.call(&co, "e0_task_delegate", assign)
            .unwrap_err()
            .to_string()
            .contains("已有负责人")
    );
    assert!(first["end_turn"] == true);
    assert_eq!(lab.list(&co)?["groups"][1]["items"][1]["kind"], "reproduce");
    assert_eq!(
        lab.count("SELECT count(*) FROM jobs WHERE kind='delegate'")?,
        1
    );
    Ok(())
}

#[test]
fn handback_is_not_a_reply_and_stop_cleans_the_whole_list() -> Result<()> {
    let lab = Lab::new()?;
    let co = lab.send("改项目代码")?;
    let task = field(&co, "id");
    let started = lab.call(
        &co,
        "e0_work_start",
        json!({"project":lab.repo,"items":["改布局"]}),
    )?;
    let item = &started["items"][0]["item_id"];
    lab.call(
        &co,
        "e0_task_delegate",
        json!({"member":"en-1","item_id":item,"text":"修改布局"}),
    )?;
    assert_eq!(
        lab.count("SELECT count(*) FROM jobs WHERE state='running'")?,
        0
    );
    let worker = lab.claim(task, "delegate")?;
    let (tree, draft) = environment::prepare(&lab.store.root, &worker, "en-1")?;
    assert_eq!(json!(tree), started["worktree"]);
    fs::write(tree.join("界面.txt"), "改动\n")?;
    lab.store
        .write(|db| resource(db, task, "draft", "草稿目录", &format!("{task}/en-1")))?;
    assert!(lab.finish(&worker, "交回候选")?.is_none());
    let list = lab.list(&co)?;
    assert_eq!(list["groups"][0]["done"], 1);
    assert_eq!(list["groups"][2]["done"], 1);
    assert_eq!(list["groups"][2]["total"], 3);
    assert_eq!(list["files"], json!(["界面.txt"]));
    assert_ne!(list["state"], "done");
    assert_eq!(
        lab.count("SELECT count(*) FROM messages WHERE kind='answer'")?,
        0
    );
    let resume = lab.claim(task, "work_result")?;
    assert!(field(&resume, "prompt").contains(item.as_str().unwrap()));
    let reply = lab.finish(&resume, "已交候选，正在独立验证")?.unwrap();
    let list = lab.list(&co)?;
    assert_eq!(list["groups"][2]["items"][0]["proof"], reply);
    assert_eq!(list["groups"][2]["done"], 2);
    assert_eq!(list["state"], "waiting");
    assert!(!cleanup(&lab.store, &[])?);
    lab.store.write(|db| control::stop(db, task, "手动停止"))?;
    assert!(cleanup(&lab.store, &[])?);
    assert!(!tree.exists() && !draft.exists());
    assert!(!cleanup(&lab.store, &[])?);
    let list = lab.list(&co)?;
    assert_eq!(list["state"], "stopped");
    assert_eq!(list["groups"][3]["done"], list["groups"][3]["total"]);
    assert_eq!(fs::read_to_string(lab.repo.join("界面.txt"))?, "个人改动");
    assert_eq!(fs::read_to_string(lab.repo.join("未提交.txt"))?, "保留");
    Ok(())
}

#[test]
fn self_project_is_main_and_a_group_wakes_the_coordinator_once() -> Result<()> {
    let lab = Lab::new()?;
    lab.store.write(|db| {
        Ok(db.execute(
            "UPDATE approval_policy SET body=? WHERE kind='source'",
            [json!({"directory":lab.repo}).to_string()],
        )?)
    })?;
    let co = lab.send("修复 e0 界面")?;
    let task = field(&co, "id");
    let root = &lab.store.root;
    let started = lab.call(
        &co,
        "e0_work_start",
        json!({"project":"e0-self","items":["修复 e0 界面"],"fix":true}),
    )?;
    let item = &started["items"][0]["item_id"];
    assert_eq!(
        started["base"],
        environment::git(&lab.repo, &["rev-parse", "main"])?
    );
    let tree = Path::new(field(&started, "worktree"));
    assert_eq!(fs::read_to_string(tree.join("界面.txt"))?, "基线");
    assert_eq!(lab.list(&co)?["goal_id"], "e0-self");
    let group=lab.call(&co,"e0_group_create",json!({"item_id":item,"mission":"修复","name":"临时修复群","work_scope":"界面","exit_when":"交回"}))?;
    let group = field(&group, "id");
    environment::init(&environment::work(root, group))?;
    lab.store.write(|db| ensemble::prepared(db, root, group))?;
    let d = lab.call(
        &co,
        "e0_task_delegate",
        json!({"item_id":item,"group":group,"rev":1,"text":"仅修复布局"}),
    )?;
    let target = field(&d, "target_task");
    let assigned = lab.claim(target, "group_delegate")?;
    assert_eq!(environment::candidate(root, &assigned), tree);
    lab.call(
        &assigned,
        "e0_task_claim",
        json!({"delegation":d["id"],"rev":1}),
    )?;
    fs::write(tree.join("界面.txt"), "已改")?;
    assert!(lab.finish(&assigned, "完成改动")?.is_none());
    let down = lab
        .store
        .read(|db| one(db, "SELECT * FROM tasks WHERE id=?", [target]))?;
    environment::cleanup(&lab.store, &down)?;
    for _ in 0..2 {
        lab.store.write(ensemble::settle)?;
    }
    assert_eq!(
        lab.count("SELECT count(*) FROM jobs WHERE kind='group_result' AND state='queued'")?,
        1
    );
    assert!(tree.exists());
    let resumed = lab.claim(task, "group_result")?;
    assert!(field(&resumed, "prompt").contains(item.as_str().unwrap()));
    assert_eq!(lab.list(&co)?["groups"][0]["done"], 1);
    lab.finish(&resumed, "正在跟进")?;
    assert_eq!(
        lab.count("SELECT count(*) FROM messages WHERE kind='answer' AND goal_id=''")?,
        1
    );
    Ok(())
}

impl Lab {
    fn dispatch(&self, co: &Value, item: &Value) -> Result<Value> {
        self.call(
            co,
            "e0_task_delegate",
            json!({"member":"en-1","text":"修改界面","item_id":item["item_id"]}),
        )?;
        self.claim(field(co, "id"), "delegate")
    }

    fn verify(&self, co: &Value) -> Result<Value> {
        let task = field(co, "id");
        self.call(co, "e0_verify_request", json!({"text":"核对提交的文件"}))?;
        assert!(self.finish(co, "等待验证")?.is_none());
        let verifier = self.claim(task, "verify")?;
        self.store.write(|db| event(db,"receipt",task,"ve-1",json!({
            "attempt_id":verifier["attempt_id"],"stage":"completed","item":{"type":"commandExecution","exitCode":0}
        })))?;
        let result=self.call(&verifier,"e0_verification_submit",json!({
            "method":"独立读取","expected":"新版","observed":"新版","scope":"界面","gaps":"无","verdict":"supported"
        }))?;
        assert_eq!(result["verdict"], "supported");
        assert!(self.finish(&verifier, "验证通过")?.is_none());
        self.claim(task, "feedback")
    }
}

#[test]
fn archive_survives_cleanup_and_all_four_sections_settle_once() -> Result<()> {
    let lab = Lab::new()?;
    let co = lab.send("修改两处界面")?;
    let task = field(&co, "id");
    let start = lab.call(
        &co,
        "e0_work_start",
        json!({"project":lab.repo,"items":["第一处","第二处"]}),
    )?;
    let file = Path::new(field(&start, "worktree")).join("界面.txt");
    let mut owner = co.clone();
    let mut commits = Vec::new();
    for (i, text) in ["一版\n", "二版\n"].iter().enumerate() {
        let worker = lab.dispatch(&owner, &start["items"][i])?;
        fs::write(&file, text)?;
        lab.finish(&worker, "交回")?;
        let list = lab.list(&co)?;
        assert_eq!(list["groups"][2]["done"], 1);
        assert_eq!(list["groups"][1]["done"], 2);
        commits.push(field(&list, "candidate").to_owned());
        let result = lab.claim(task, "work_result")?;
        owner = lab.verify(&result)?;
        assert_eq!(lab.list(&co)?["groups"][1]["done"], 3);
    }
    assert_ne!(commits[0], commits[1]);
    assert_eq!(
        lab.count("SELECT count(*) FROM work_items WHERE kind='backup'")?,
        1
    );
    let reply = lab.finish(&owner, "两处都完成了")?.unwrap();
    assert_eq!(lab.list(&co)?["state"], "waiting");
    assert!(!cleanup(&lab.store, &[task.to_owned()])?);
    let dir = file.parent().unwrap().parent().unwrap();
    let bundle = dir.join(format!("{}.bundle", commits[1]));
    let bytes = fs::read(&bundle)?;
    fs::write(&bundle, "损坏")?;
    assert!(cleanup(&lab.store, &[]).is_err());
    assert!(file.exists());
    assert_eq!(lab.list(&co)?["state"], "waiting");
    fs::write(&bundle, &bytes)?;
    let resumed = Store::create(&lab.store.root)?;
    recover(&resumed)?;
    assert!(cleanup(&resumed, &[])?);
    assert!(!cleanup(&resumed, &[])?);
    let list = lab.list(&co)?;
    assert_eq!(list["state"], "done");
    assert_eq!(list["groups"][2]["items"][0]["proof"], reply);
    for group in list["groups"].as_array().unwrap() {
        assert_eq!(group["done"], group["total"]);
    }
    assert_eq!(
        lab.count("SELECT count(*) FROM events WHERE kind='task.completed'")?,
        1
    );
    assert!(!dir.exists());
    let archive=lab.store.read(|db| one(db,"SELECT json_extract(data,'$.archive') path FROM events WHERE kind='work.retiring' AND task_id=?",[task]))?;
    let restored = lab._dir.path().join("还原");
    environment::git(
        lab._dir.path(),
        &[
            "clone",
            "-q",
            "-b",
            field(&start, "branch"),
            "--",
            field(&archive, "path"),
            "还原",
        ],
    )?;
    assert_eq!(
        environment::git(&restored, &["rev-parse", "HEAD"])?,
        commits[1]
    );
    assert_eq!(
        environment::git(&restored, &["rev-parse", "HEAD~1"])?,
        commits[0]
    );
    assert_eq!(fs::read_to_string(restored.join("界面.txt"))?, "二版\n");
    assert_eq!(fs::read_to_string(lab.repo.join("界面.txt"))?, "个人改动");
    Ok(())
}

#[test]
fn startup_only_releases_unregistered_owned_trees_after_the_lease() -> Result<()> {
    let lab = Lab::new()?;
    let start = Start::prepare(&lab.store, String::new(), 0)?;
    let pending = start.dir.path().to_owned();
    let unrelated = pending.with_file_name("W-elsewhere");
    fs::create_dir(&unrelated)?;
    fs::write(unrelated.join(".owner"), "其他宿主")?;
    recover(&lab.store)?;
    assert!(pending.exists());
    let _ = start.dir.keep();
    drop(start._lease);
    recover(&lab.store)?;
    assert!(!pending.exists() && unrelated.exists());
    let empty = lab.repo.with_file_name("无主线");
    fs::create_dir(&empty)?;
    assert!(Start::prepare(&lab.store, empty.to_str().unwrap().to_owned(), 0).is_err());
    assert_eq!(fs::read_dir(lab.store.root.join("trees"))?.count(), 1);
    Ok(())
}

#[test]
fn review_feedback_can_only_resume_the_assigned_producer() -> Result<()> {
    let lab = Lab::new()?;
    let co = lab.send("修改后检查")?;
    let task = field(&co, "id");
    let start = lab.call(
        &co,
        "e0_work_start",
        json!({"project":lab.repo,"items":["排版"]}),
    )?;
    let en = lab.dispatch(&co, &start["items"][0])?;
    let file = Path::new(field(&start, "worktree")).join("界面.txt");
    fs::write(&file, "草案\n")?;
    lab.call(&en, "e0_check_request", json!({"text":"核对草案"}))?;
    lab.finish(&en, "待反馈")?;
    assert_eq!(
        lab.count("SELECT count(*) FROM jobs WHERE kind='work_result'")?,
        0
    );
    let ch = lab.claim(task, "check")?;
    assert!(ch["work_item"].is_null());
    lab.finish(&ch, "需要再改")?;
    let feedback = lab.claim(task, "feedback")?;
    assert_eq!(feedback["worker"], en["worker"]);
    assert_eq!(feedback["work_item"], en["work_item"]);
    assert_eq!(feedback["worktree"], en["worktree"]);
    fs::write(&file, "修正稿\n")?;
    lab.finish(&feedback, "交回修正稿")?;
    let result = lab.claim(task, "work_result")?;
    assert_eq!(result["worker"], co["worker"]);
    assert!(result["work_item"].is_null());
    assert_eq!(lab.list(&co)?["groups"][0]["done"], 1);
    assert_eq!(
        lab.count("SELECT count(*) FROM jobs WHERE kind='work_result'")?,
        1
    );
    Ok(())
}

#[test]
fn changed_request_revokes_the_old_attempt_and_old_proofs() -> Result<()> {
    let lab = Lab::new()?;
    let co = lab.send("先做一个版本")?;
    let task = field(&co, "id");
    let start = lab.call(
        &co,
        "e0_work_start",
        json!({"project":lab.repo,"items":["改动"]}),
    )?;
    let first = lab.dispatch(&co, &start["items"][0])?;
    let file = Path::new(field(&start, "worktree")).join("界面.txt");
    fs::write(&file, "第一版\n")?;
    lab.finish(&first, "交回第一版")?;
    let next = lab.claim(task, "work_result")?;
    let owner = lab.verify(&next)?;
    lab.finish(&owner, "已回复")?;
    for index in 2..=3 {
        let input = lab.store.write(|db| {
            ingress::send(
                db,
                &json!({"task_id":task,"text":format!("改成第{index}版")}),
            )
        })?;
        assert_eq!(input["task_id"], task);
        assert!(!cleanup(&lab.store, &[])?);
        let list = lab.list(&co)?;
        assert_eq!(list["groups"][0]["done"], 0);
        assert_eq!(list["groups"][1]["done"], 1);
        assert_eq!(list["groups"][2]["done"], 0);
        assert_eq!(lab.count("SELECT count(*) FROM work_turns")?, 0);
        let reconsider = lab.claim(task, "reconsider")?;
        let worker = lab.dispatch(&reconsider, &start["items"][0])?;
        assert_eq!(worker["worktree"], first["worktree"]);
        fs::write(&file, format!("第{index}版\n"))?;
        if index == 3 {
            lab.finish(&worker, "交回终稿")?;
        }
    }
    assert_eq!(
        lab.count("SELECT count(*) FROM jobs WHERE kind='delegate' AND state='stopped'")?,
        1
    );
    let result = lab.claim(task, "work_result")?;
    lab.finish(&result, "第三版")?;
    assert_eq!(lab.list(&co)?["state"], "waiting");
    assert!(!cleanup(&lab.store, &[])?);
    Ok(())
}

#[test]
fn stop_after_unknown_preserves_unsubmitted_changes_and_removes_the_copy() -> Result<()> {
    let lab = Lab::new()?;
    let co = lab.send("做到一半中断")?;
    let task = field(&co, "id");
    let start = lab.call(
        &co,
        "e0_work_start",
        json!({"project":lab.repo,"items":["修改"]}),
    )?;
    let worker = lab.dispatch(&co, &start["items"][0])?;
    let work = Path::new(field(&start, "worktree"));
    fs::write(work.join("未交回"), "中断前的进度")?;
    lab.store
        .write(|db| queue::unknown(db, field(&worker, "job_id"), "连接断开"))?;
    assert!(!cleanup(&lab.store, &[])?);
    lab.store.write(|db| control::stop(db, task, "手动停止"))?;
    assert!(cleanup(&lab.store, &[])?);
    assert!(!work.exists());
    assert_eq!(lab.list(&co)?["state"], "stopped");
    assert_eq!(
        fs::read_dir(lab.store.root.join("artifacts").join(task))?.count(),
        1
    );
    Ok(())
}

#[test]
fn concurrent_starts_only_keep_the_committed_tree() -> Result<()> {
    let lab = Lab::new()?;
    for same_call in [true, false] {
        let co = lab.send("并发准备清单")?;
        let args = json!({"project":lab.repo,"items":["修改界面"]});
        let prepare = |id| {
            ensemble::prepare_call(&lab.store, field(&co, "job_id"), id, "e0_work_start", &args)
        };
        // 两边都在看不到对方事务的情况下完成了建仓，再同时登记。
        let first = prepare("first")?;
        let second = prepare(if same_call { "first" } else { "second" })?;
        let barrier = std::sync::Barrier::new(2);
        let (a, b) = std::thread::scope(|s| {
            let gate = &barrier;
            let other = s.spawn(move || {
                gate.wait();
                first.run()
            });
            barrier.wait();
            let result = second.run();
            (other.join().unwrap(), result)
        });
        if same_call {
            assert_eq!(a?, b?);
        } else {
            assert_ne!(a.is_ok(), b.is_ok());
        }
        assert_eq!(lab.list(&co)?["groups"][0]["total"], 1);
        assert_eq!(fs::read_dir(lab.store.root.join("trees"))?.count(), 1);
        lab.store
            .write(|db| control::stop(db, field(&co, "id"), "停止本次工作"))?;
        assert!(cleanup(&lab.store, &[])?);
        assert_eq!(fs::read_dir(lab.store.root.join("trees"))?.count(), 0);
    }
    Ok(())
}

#[test]
fn failed_preservation_does_not_block_other_lists_or_mark_them_twice() -> Result<()> {
    let lab = Lab::new()?;
    let mut pending = Vec::new();
    for text in ["必须保留", "正常回收"] {
        let co = lab.send(text)?;
        let start = lab.call(
            &co,
            "e0_work_start",
            json!({"project":lab.repo,"items":[text]}),
        )?;
        let task = field(&co, "id");
        let worker = lab.dispatch(&co, &start["items"][0])?;
        let tree = PathBuf::from(field(&start, "worktree"));
        fs::write(tree.join("界面.txt"), text)?;
        lab.finish(&worker, "交回候选")?;
        lab.store.write(|db| control::stop(db, task, "手动停止"))?;
        let bundle = tree
            .parent()
            .unwrap()
            .join(format!("{}.bundle", field(&lab.list(&co)?, "candidate")));
        pending.push((co, tree, bundle));
    }
    let (bad, tree, bundle) = &pending[0];
    let (_, other, _) = &pending[1];
    let bytes = fs::read(bundle)?;
    fs::write(bundle, "损坏")?;
    assert!(cleanup(&lab.store, &[]).is_err());
    assert!(tree.exists());
    assert!(!other.exists());
    assert_eq!(lab.list(bad)?["groups"][3]["done"], 0);
    fs::write(bundle, &bytes)?;
    let row = lab.store.read(|db| one(db, READY, []))?;
    assert!(preserve(&lab.store, &row, tree.parent().unwrap())?);
    // 已归档但没有记完清理回执时重启，不能绕过归档完整性核对。
    let archive = lab
        .store
        .root
        .join("artifacts")
        .join(field(bad, "id"))
        .join(bundle.file_name().unwrap());
    fs::remove_file(&archive)?;
    let resumed = Store::create(&lab.store.root)?;
    assert!(cleanup(&resumed, &[]).is_err());
    assert!(tree.exists());
    fs::write(&archive, &bytes)?;
    assert!(cleanup(&resumed, &[])?);
    assert!(!tree.exists());
    assert!(!cleanup(&resumed, &[])?);
    assert_eq!(
        lab.count("SELECT count(*) FROM events WHERE kind='work.retiring'")?,
        2
    );
    assert_eq!(
        lab.count("SELECT count(*) FROM events WHERE kind='work.cleaned'")?,
        lab.count("SELECT count(*) FROM work_items WHERE section='clean'")?
    );
    Ok(())
}

#[test]
fn nested_delegation_returns_write_access_only_to_the_original_group() -> Result<()> {
    let lab = Lab::new()?;
    let co = lab.send("按项拆开委派")?;
    let task = field(&co, "id");
    let start = lab.call(
        &co,
        "e0_work_start",
        json!({"project":lab.repo,"items":["统筹修复","改布局"]}),
    )?;
    let first = &start["items"][0]["item_id"];
    let second = &start["items"][1]["item_id"];
    let group=lab.call(&co,"e0_group_create",json!({"item_id":first,"mission":"修复","name":"修复群","work_scope":"界面","exit_when":"交回"}))?;
    let group = field(&group, "id");
    environment::init(&environment::work(&lab.store.root, group))?;
    lab.store
        .write(|db| ensemble::prepared(db, &lab.store.root, group))?;
    let dispatch = |item: &Value| {
        lab.call(
            &co,
            "e0_task_delegate",
            json!({"item_id":item,"group":group,"rev":1,"text":"按项处理"}),
        )
    };
    assert!(dispatch(second).is_err());
    let delegation = dispatch(first)?;
    let target = field(&delegation, "target_task");
    let owner = lab.claim(target, "group_delegate")?;
    assert_eq!(owner["work_item"], *first);
    lab.call(
        &owner,
        "e0_task_claim",
        json!({"delegation":delegation["id"],"rev":1}),
    )?;
    let engineer = lab.store.read(|db| {
        Ok(db.query_row(
            "SELECT id FROM members WHERE group_id=? AND role='en' LIMIT 1",
            [group],
            |r| r.get::<_, String>(0),
        )?)
    })?;
    lab.call(
        &owner,
        "e0_task_delegate",
        json!({"item_id":second,"member":engineer,"text":"改布局"}),
    )?;
    let member = lab.claim(target, "delegate")?;
    assert_eq!(member["work_item"], *second);
    assert_eq!(member["worktree"], owner["worktree"]);
    fs::write(
        Path::new(field(&start, "worktree")).join("界面.txt"),
        "改完\n",
    )?;
    assert!(lab.finish(&member, "已改布局")?.is_none());
    let resumed = lab.claim(target, "work_result")?;
    assert_eq!(resumed["worker"], owner["worker"]);
    assert_eq!(resumed["work_item"], *first);
    assert_eq!(lab.list(&co)?["groups"][0]["done"], 1);
    assert_eq!(
        lab.count("SELECT count(*) FROM jobs WHERE kind='group_result' AND state='queued'")?,
        0
    );
    assert!(lab.finish(&resumed, "整项交回")?.is_none());
    let down = lab
        .store
        .read(|db| one(db, "SELECT * FROM tasks WHERE id=?", [target]))?;
    environment::cleanup(&lab.store, &down)?;
    for _ in 0..2 {
        lab.store.write(ensemble::settle)?;
    }
    assert_eq!(
        lab.count("SELECT count(*) FROM jobs WHERE kind='group_result' AND state='queued'")?,
        1
    );
    let upstream = lab.claim(task, "group_result")?;
    assert!(upstream["work_item"].is_null());
    assert_eq!(lab.list(&co)?["groups"][0]["done"], 2);
    assert!(field(&upstream, "prompt").contains(first.as_str().unwrap()));
    Ok(())
}

#[test]
fn cleanup_invalidates_a_candidate_changed_after_the_last_review() -> Result<()> {
    let lab = Lab::new()?;
    let co = lab.send("改动后再检查")?;
    let task = field(&co, "id");
    let start = lab.call(
        &co,
        "e0_work_start",
        json!({"project":lab.repo,"items":["改布局"]}),
    )?;
    let worker = lab.dispatch(&co, &start["items"][0])?;
    let file = Path::new(field(&start, "worktree")).join("界面.txt");
    fs::write(&file, "已核对\n")?;
    lab.finish(&worker, "交回")?;
    let result = lab.claim(task, "work_result")?;
    let owner = lab.verify(&result)?;
    lab.finish(&owner, "已交付")?;
    assert_eq!(lab.list(&co)?["groups"][2]["done"], 3);
    fs::write(&file, "复核后发生变化\n")?;
    assert!(!cleanup(&lab.store, &[])?);
    assert!(!cleanup(&lab.store, &[])?);
    let list = lab.list(&co)?;
    assert_eq!(list["state"], "waiting");
    assert_eq!(list["groups"][1]["done"], 1);
    assert_eq!(list["groups"][2]["done"], 0);
    assert_eq!(
        lab.count("SELECT count(*) FROM events WHERE kind='work.changed'")?,
        1
    );
    assert_eq!(
        lab.count("SELECT count(*) FROM events WHERE kind='work.retiring'")?,
        0
    );
    assert_eq!(fs::read_to_string(&file)?, "复核后发生变化\n");
    lab.store
        .write(|db| control::stop(db, task, "保留新进度并停止"))?;
    assert!(cleanup(&lab.store, &[])?);
    assert!(!file.exists());
    let entry=lab.store.read(|db|one(db,"SELECT json_extract(data,'$.archive') path FROM events WHERE kind='work.retiring' AND task_id=?",[task]))?;
    let root = lab._dir.path();
    environment::git(
        root,
        &[
            "clone",
            "-q",
            "-b",
            field(&start, "branch"),
            "--",
            field(&entry, "path"),
            "停止后的归档",
        ],
    )?;
    assert_eq!(
        fs::read_to_string(root.join("停止后的归档/界面.txt"))?,
        "复核后发生变化\n"
    );
    Ok(())
}
