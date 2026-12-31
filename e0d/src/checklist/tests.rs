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

    fn verify(&self, co: &Value) -> Result<()> {
        let task = field(co, "id");
        self.call(co, "e0_verify_request", json!({"text":"核对提交的文件"}))?;
        assert!(self.finish(co, "已核对交回的界面")?.is_none());
        self.submit_verification(task)?;
        assert_eq!(
            self.count("SELECT count(*) FROM jobs WHERE kind='feedback'")?,
            0
        );
        Ok(())
    }

    fn submit_verification(&self, task: &str) -> Result<()> {
        let verifier = self.claim(task, "verify")?;
        self.store.write(|db| event(db,"receipt",task,"ve-1",json!({
            "attempt_id":verifier["attempt_id"],"stage":"completed","item":{"type":"commandExecution","exitCode":0}
        })))?;
        let result=self.call(&verifier,"e0_verification_submit",json!({
            "method":"独立读取","expected":"新版","observed":"新版","scope":"界面","gaps":"无","verdict":"supported"
        }))?;
        assert_eq!(result["verdict"], "supported");
        assert!(self.finish(&verifier, "验证通过")?.is_none());
        Ok(())
    }

    fn deliver(&self, task: &str) -> Result<String> {
        self.store.write(|db| {
            let row = one(
                db,
                "SELECT id FROM messages WHERE task_id=? AND text='已修好，排队合并'",
                [task],
            )?;
            // 这组测试只验交付后的保全和清理，队列有单独的批次替身。
            db.execute(
                "UPDATE work_merges SET stage='merged' WHERE list_id=?",
                [task],
            )?;
            complete(db, task, "merge", "测试合并回执")?;
            Ok(field(&row, "id").to_owned())
        })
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
        owner = lab.claim(task, "work_result")?;
    }
    lab.verify(&owner)?;
    assert_eq!(lab.list(&co)?["groups"][1]["done"], 4);
    assert_ne!(commits[0], commits[1]);
    assert_eq!(
        lab.count("SELECT count(*) FROM work_items WHERE kind='backup'")?,
        1
    );
    let reply = lab.deliver(task)?;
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
    lab.verify(&next)?;
    lab.deliver(task)?;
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
    lab.verify(&result)?;
    lab.deliver(task)?;
    assert_eq!(lab.list(&co)?["groups"][2]["done"], 4);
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

fn three_reviews(problem: bool, source_last: bool) -> Result<()> {
    let lab = Lab::new()?;
    let co = lab.send("三项独立意见")?;
    let task = field(&co, "id");
    let start = lab.call(
        &co,
        "e0_work_start",
        json!({"project":"资料","items":["核对材料"]}),
    )?;
    let worker = lab.dispatch(&co, &start["items"][0])?;
    lab.finish(&worker, "返回原件")?;
    let result = lab.claim(task, "work_result")?;
    lab.call(&result, "e0_check_request", json!({"text":"检查数字"}))?;
    lab.call(&result, "e0_verify_request", json!({"text":"核对原件"}))?;
    lab.call(&result, "e0_verify_request", json!({"text":"核对范围"}))?;
    if !source_last {
        lab.finish(&result, "已核对两份原件")?;
    }
    let checker = lab.claim(task, "check")?;
    let verdict = if problem { "contradicted" } else { "supported" };
    lab.call(
        &checker,
        "e0_review_submit",
        json!({"verdict":verdict,"evidence":"数字对照表"}),
    )?;
    assert!(
        lab.call(
            &checker,
            "e0_review_submit",
            json!({"verdict":"supported","evidence":"覆盖意见"})
        )
        .is_err()
    );
    lab.finish(&checker, "检查者的意见")?;
    lab.submit_verification(task)?;
    let wakes = "SELECT count(*) FROM jobs WHERE kind='feedback'";
    let answers = "SELECT count(*) FROM messages WHERE kind='answer'";
    assert_eq!(lab.count(wakes)?, 0);
    assert_eq!(lab.count(answers)?, 0);
    lab.submit_verification(task)?;
    if source_last {
        assert_eq!(lab.count(wakes)?, 0);
        assert_eq!(lab.count(answers)?, 0);
        lab.finish(&result, "已核对两份原件")?;
    }
    lab.store
        .write(|db| review::settle(db, field(&result, "job_id")))?;
    assert_eq!(
        lab.count("SELECT count(*) FROM events WHERE kind='work.reviewed'")?,
        1
    );
    assert_eq!(
        lab.count("SELECT count(*) FROM work_reviews WHERE summary<>'' AND receipt<>''")?,
        3
    );
    assert_eq!(lab.count(wakes)?, i64::from(problem));
    assert_eq!(lab.count(answers)?, i64::from(!problem));
    if problem {
        let feedback = lab.claim(task, "feedback")?;
        assert_eq!(feedback["worker"], co["worker"]);
        assert!(field(&feedback, "prompt").contains("数字对照表"));
        assert_eq!(lab.list(&co)?["groups"][0]["done"], 0);
        let worker = lab.dispatch(&feedback, &start["items"][0])?;
        lab.finish(&worker, "重新交回")?;
        let next = lab.claim(task, "work_result")?;
        lab.call(&next, "e0_verify_request", json!({"text":"核对修正"}))?;
        lab.finish(&next, "修正后已通过")?;
        lab.submit_verification(task)?;
        assert_eq!(lab.count(wakes)?, 1);
        assert_eq!(lab.count(answers)?, 1);
    } else {
        assert_eq!(
            lab.count(
                "SELECT count(*) FROM work_items WHERE kind='review' AND completed_at IS NOT NULL"
            )?,
            3
        );
        assert_eq!(
            lab.count(
                "SELECT count(*) FROM messages WHERE text='已核对两份原件' AND member_id='co-1'"
            )?,
            1
        );
    }
    assert!(cleanup(&lab.store, &[])?);
    Ok(())
}

#[test]
fn three_passed_reviews_deliver_once_without_waking_coordinator() -> Result<()> {
    three_reviews(false, false)?;
    three_reviews(false, true)
}

#[test]
fn three_reviews_keep_first_objection_and_return_work_once() -> Result<()> {
    three_reviews(true, true)?;
    three_reviews(true, false)
}

#[test]
fn blocked_environment_suspends_work_and_recovers_once() -> Result<()> {
    let lab = Lab::new()?;
    let mut pending = vec![];
    for title in ["核对一", "核对二"] {
        let co = lab.send(title)?;
        let task = field(&co, "id");
        let mut start = Start::prepare(&lab.store, lab.repo.to_string_lossy().into(), 0)?;
        let bad = lab.repo.join("界面.txt");
        start.blocked = preflight::probe_in(&lab.store, false, &bad);
        assert_eq!(start.blocked, Some("temporary"));
        let result = lab.store.write(|db| {
            let result = start.register(
                db,
                task,
                "co-1",
                &json!({"project":lab.repo,"items":[title]}),
            )?;
            assert_eq!(result["end_turn"], true);
            yield_turn(db, field(&co, "job_id"), field(&co, "attempt_id"))?;
            assert!(queue::runnable(db, i64::MAX)?.is_empty());
            Ok(result)
        })?;
        let _ = start.dir.keep();
        let list = lab.list(&co)?;
        assert_eq!(list["state"], "waiting");
        assert_eq!(list["groups"][1]["items"][0]["kind"], "environment");
        assert_eq!(list["groups"][1]["done"], 0);
        assert!(field(&list["blocked"], "reason").contains("/private/tmp"));
        assert!(lab.claim(task, "work_resume").is_err());
        pending.push((co, result));
    }
    let retry = |error| {
        lab.store.write(|db| {
            db.execute("UPDATE work_blocks SET retry_at=0", [])?;
            Ok(())
        })?;
        preflight::retry(&lab.store, &AtomicBool::new(false), |_| error)
    };
    assert!(!retry(Some("temporary"))?);
    assert!(!retry(Some("temporary"))?);
    assert_eq!(lab.count("SELECT count(*) FROM problems WHERE state='blocked' AND goal_id='e0-self' AND frequency=1")?,1);
    assert_eq!(
        lab.count("SELECT count(*) FROM events WHERE kind='problem.opened'")?,
        1
    );
    assert_eq!(
        lab.count("SELECT count(*) FROM jobs WHERE kind IN ('verify','delegate')")?,
        0
    );
    let details = lab.store.read(crate::improve::summary)?;
    assert_eq!(details["problems"][0]["reproduce"], "临时目录无法写入");
    assert!(field(&details["problems"][0], "action").contains("/private/tmp"));
    assert!(retry(None)?);
    assert!(!retry(None)?);
    assert_eq!(
        lab.count("SELECT count(*) FROM problems WHERE state='resolved'")?,
        1
    );
    for (co, start) in pending {
        let list = lab.list(&co)?;
        assert_eq!(list["groups"][1]["done"], 1);
        assert!(list["blocked"].is_null());
        let resumed = lab.claim(field(&co, "id"), "work_resume")?;
        let _ = lab.dispatch(&resumed, &start["items"][0])?;
    }
    Ok(())
}

#[test]
fn host_check_is_shared_across_members_and_expires_on_change() -> Result<()> {
    let lab = Lab::new()?;
    let co = lab.send("改完后核对差异")?;
    let task = field(&co, "id");
    let start = lab.call(
        &co,
        "e0_work_start",
        json!({"project":lab.repo,"items":["改动"]}),
    )?;
    for bad in [
        json!({"kind":"full"}),
        json!({"kind":"package"}),
        json!({"kind":"rust","target":"lib"}),
        json!({"kind":"desktop","target":"../x.test.ts","case":"一个用例"}),
        json!({"kind":"diff","command":"true"}),
    ] {
        assert!(lab.call(&co, "e0_check", bad).is_err());
    }
    assert!(
        lab.call(&co, "e0_command", json!({"command":"true"}))
            .is_err()
    );
    let worker = lab.dispatch(&co, &start["items"][0])?;
    let file = Path::new(field(&start, "worktree")).join("界面.txt");
    fs::write(&file, "第一版\n")?;
    let check = || lab.call(&worker, "e0_check", json!({"kind":"diff"}));
    let (a, b) = std::thread::scope(|s| {
        let a = s.spawn(check);
        let b = check();
        (a.join().unwrap(), b)
    });
    let a = a?;
    let b = b?;
    assert_eq!(a["passed"], true);
    assert_ne!(a["reused"], b["reused"]);
    assert_eq!(a["receipt"], b["receipt"]);
    assert_eq!(
        lab.count("SELECT count(*) FROM events WHERE kind='work.checked'")?,
        1
    );
    fs::write(&file, "第二版\n")?;
    lab.finish(&worker, "已改好")?;
    let owner = lab.claim(task, "work_result")?;
    assert_eq!(
        lab.count(
            "SELECT count(*) FROM work_items WHERE kind='diff' AND completed_at IS NOT NULL"
        )?,
        1
    );
    assert_eq!(
        lab.count("SELECT count(*) FROM work_items WHERE kind='host'")?,
        0
    );
    let fresh = lab.call(&owner, "e0_check", json!({"kind":"diff"}))?;
    assert_eq!(fresh["reused"], true);
    assert_eq!(
        lab.count("SELECT count(*) FROM events WHERE kind='work.checked'")?,
        1
    );
    assert_ne!(fresh["tree_hash"], a["tree_hash"]);
    lab.call(&owner, "e0_verify_request", json!({"text":"复查差异"}))?;
    lab.finish(&owner, "已完成")?;
    let verifier = lab.claim(task, "verify")?;
    let shared = lab.call(&verifier, "e0_check", json!({"kind":"diff"}))?;
    assert_eq!(shared["reused"], true);
    assert_eq!(shared["receipt"], fresh["receipt"]);
    let report=lab.call(&verifier,"e0_verification_submit",json!({"method":"复核实际改动","expected":"第二版","observed":"第二版","scope":"界面","gaps":"无","verdict":"supported"}))?;
    assert_eq!(report["verdict"], "supported");
    lab.finish(&verifier, "核对通过")?;
    assert_eq!(lab.count("SELECT count(*) FROM work_checks")?, 2);
    assert_eq!(
        lab.count(
            "SELECT count(*) FROM work_items WHERE section='check' AND completed_at IS NULL"
        )?,
        0
    );
    Ok(())
}

#[test]
#[cfg_attr(e0_replay_tests, ignore = "需要在外层独立验证命令沙箱")]
fn host_runs_one_named_case_with_a_persistent_build_cache() -> Result<()> {
    let lab = Lab::new()?;
    let co = lab.send("运行具名回归用例")?;
    let start = lab.call(
        &co,
        "e0_work_start",
        json!({"project":lab.repo,"items":["实现"]}),
    )?;
    let worker = lab.dispatch(&co, &start["items"][0])?;
    let dir = Path::new(field(&start, "worktree")).join("e0d");
    fs::create_dir_all(dir.join("tests"))?;
    fs::write(
        dir.join("Cargo.toml"),
        "[package]\nname='sample'\nversion='0.1.0'\nedition='2024'\n",
    )?;
    fs::write(
        dir.join("Cargo.lock"),
        "version = 4\n[[package]]\nname='sample'\nversion='0.1.0'\n",
    )?;
    fs::write(
        dir.join("tests/named.rs"),
        "#[test] fn selected(){} #[test] fn other(){panic!()}",
    )?;
    let check = |name: &str| {
        lab.call(
            &worker,
            "e0_check",
            json!({"kind":"rust","target":"named","case":name}),
        )
    };
    let first = check("selected")?;
    assert_eq!(first["passed"], true, "{first}");
    assert_eq!(check("selected")?["reused"], true);
    let miss = check("absent")?;
    assert_eq!(miss["passed"], false, "{miss}");
    assert_eq!(miss["matched"], false);
    assert!(!dir.join("target").exists());
    let row = lab.store.read(|db| check::source(db, field(&co, "id")))?;
    let cache = check::build_cache(&lab.store, &row, "check")?;
    assert!(cache.join("debug/deps").is_dir());
    Ok(())
}

use crate::kernel::merge;
use std::sync::atomic::AtomicBool;

impl Lab {
    fn queue_change(&self, name: &str, text: &str) -> Result<Value> {
        self.queue_project(json!(self.repo), name, text)
    }
    fn queue_project(&self, project: Value, name: &str, text: &str) -> Result<Value> {
        let co = self.send(name)?;
        let task = field(&co, "id");
        let start = self.call(
            &co,
            "e0_work_start",
            json!({"project":project,"items":[name]}),
        )?;
        let writer = self.dispatch(&co, &start["items"][0])?;
        fs::write(Path::new(field(&start, "worktree")).join(name), text)?;
        self.finish(&writer, "交回候选")?;
        let turn = self.claim(task, "work_result")?;
        self.verify(&turn)?;
        let waiting = self.list(&co)?;
        assert_eq!(waiting["merge"]["stage"], "queued", "{waiting}");
        assert_eq!(waiting["state"], "waiting");
        assert_eq!(waiting["groups"][2]["done"], 3);
        assert!(!cleanup(&self.store, &[])?);
        Ok(co)
    }

    fn merge(&self, remote: &mut Offline) -> Result<bool> {
        let Some(_lock) = merge::locked(&self.store)? else {
            return Ok(false);
        };
        let items = merge::prepared(&self.store)?;
        if items.is_empty() {
            return Ok(false);
        }
        merge::process(&self.store, &AtomicBool::new(false), remote, &items)
    }
}

#[derive(Default)]
struct Offline {
    suites: Vec<Vec<String>>,
    published: Vec<String>,
    fail_send: bool,
    lost_ack: bool,
}

impl merge::Backend for Offline {
    fn main(&mut self, source: &Path, repo: &Path) -> Result<(String, String)> {
        let reference = if self.published.is_empty() {
            "refs/heads/main"
        } else {
            "refs/test/accepted"
        };
        let bundle = repo.join("main.bundle");
        environment::git(
            source,
            &["bundle", "create", bundle.to_str().unwrap(), reference],
        )?;
        environment::git(repo, &["bundle", "unbundle", "main.bundle"])?;
        Ok((
            environment::git(source, &["rev-parse", reference])?,
            "离线远端".into(),
        ))
    }
    fn suite(
        &mut self,
        store: &Store,
        repo: &Path,
        rev: &str,
        _: &str,
        items: &[Value],
        current: &dyn Fn() -> Result<()>,
    ) -> Result<(bool, String)> {
        current()?;
        assert!(merge::locked(store)?.is_none());
        let mut batch = vec![];
        for row in items {
            let files = environment::git(
                repo,
                &[
                    "-c",
                    "core.quotePath=false",
                    "diff",
                    "--name-only",
                    "--no-renames",
                    &format!("{}^", field(row, "candidate")),
                    field(row, "candidate"),
                ],
            )?;
            assert!(environment::git(repo, &["show", &format!("{rev}:{files}")])?.contains(&files));
            batch.push(files);
        }
        let ok = !batch.iter().any(|v| v == "坏改动");
        self.suites.push(batch);
        Ok((ok, if ok { "整批通过" } else { "发现反例" }.into()))
    }
    fn publish(
        &mut self,
        source: &Path,
        repo: &Path,
        _: &str,
        _: &str,
        commit: &str,
    ) -> Result<()> {
        ensure!(!self.fail_send, "模拟提交前中断");
        // 只交换测试目录中的 Git 对象。既不配置远端，也不执行真实推送。
        let bundle = repo.join("发送.bundle");
        environment::git(repo, &["update-ref", "refs/test/accepted", commit])?;
        environment::git(
            repo,
            &[
                "bundle",
                "create",
                bundle.to_str().unwrap(),
                "refs/test/accepted",
            ],
        )?;
        environment::git(source, &["bundle", "unbundle", bundle.to_str().unwrap()])?;
        environment::git(source, &["update-ref", "refs/test/accepted", commit])?;
        self.published.push(commit.to_owned());
        ensure!(!self.lost_ack, "模拟已收到但未确认");
        Ok(())
    }
}

#[test]
fn merge_queue_bisects_one_bad_candidate_and_publishes_the_other_two_once() -> Result<()> {
    let lab = Lab::new()?;
    let first = lab.queue_change("甲", "甲\n")?;
    let bad = lab.queue_change("坏改动", "坏改动\n")?;
    let last = lab.queue_change("乙", "乙\n")?;
    assert_eq!(
        lab.count("SELECT count(*) FROM messages WHERE text='已修好，排队合并'")?,
        3
    );
    let mut remote = Offline::default();
    assert!(lab.merge(&mut remote)?);
    assert!(!lab.merge(&mut remote)?);
    assert_eq!(
        json!(remote.suites),
        json!([
            ["甲", "坏改动", "乙"],
            ["甲", "坏改动"],
            ["甲"],
            ["甲", "乙"]
        ])
    );
    assert_eq!(remote.published.len(), 1);
    let files = environment::git(
        &lab.repo,
        &["ls-tree", "-z", "--name-only", "-r", "refs/test/accepted"],
    )?;
    assert!(files.contains("甲") && files.contains("乙") && !files.contains("坏改动"));
    for item in [first, last] {
        let state = lab.list(&item)?;
        assert_eq!(state["merge"]["merged"], remote.published[0]);
        assert_eq!(state["groups"][2]["done"], 4);
    }
    let state = lab.list(&bad)?;
    assert_eq!(state["groups"][0]["done"], 0);
    assert!(state["merge"].is_null());
    assert_eq!(
        lab.count("SELECT count(*) FROM jobs WHERE kind='feedback'")?,
        1
    );
    let feedback = lab.claim(field(&bad, "id"), "feedback")?;
    assert!(field(&feedback, "prompt").contains("发现反例"));
    assert!(cleanup(&lab.store, &[])?);
    assert_eq!(
        lab.count("SELECT count(*) FROM tasks WHERE state='done'")?,
        2
    );
    assert_eq!(fs::read_to_string(lab.repo.join("未提交.txt"))?, "保留");
    assert_eq!(
        environment::git(&lab.repo, &["branch", "--show-current"])?,
        "other"
    );
    Ok(())
}

#[test]
fn merge_queue_reuses_one_unchanged_tree_and_recovers_missing_acknowledgement() -> Result<()> {
    let lab = Lab::new()?;
    let item = lab.queue_change("单份", "单份\n")?;
    let mut remote = Offline {
        fail_send: true,
        ..Default::default()
    };
    assert!(lab.merge(&mut remote).is_err());
    assert_eq!(lab.list(&item)?["merge"]["stage"], "sending");
    remote.fail_send = false;
    remote.lost_ack = true;
    assert!(lab.merge(&mut remote).is_err());
    assert!(lab.merge(&mut remote)?);
    assert_eq!(remote.suites.len(), 1);
    assert_eq!(remote.published.len(), 1);
    assert_eq!(
        lab.count("SELECT count(*) FROM events WHERE kind='merge.pushed'")?,
        1
    );
    assert_eq!(
        lab.count("SELECT count(*) FROM messages WHERE text='已修好，排队合并'")?,
        1
    );
    assert!(cleanup(&lab.store, &[])?);
    Ok(())
}

#[test]
fn merge_queue_retests_after_main_moves_and_removes_stopped_work() -> Result<()> {
    let lab = Lab::new()?;
    let item = lab.queue_change("主线推进", "主线推进\n")?;
    let mut remote = Offline {
        fail_send: true,
        ..Default::default()
    };
    assert!(lab.merge(&mut remote).is_err());
    let old = environment::git(&lab.repo, &["rev-parse", "main"])?;
    let tree = environment::git(&lab.repo, &["rev-parse", "main^{tree}"])?;
    let next = environment::git(
        &lab.repo,
        &["commit-tree", &tree, "-p", &old, "-m", "主线推进"],
    )?;
    environment::git(&lab.repo, &["update-ref", "refs/heads/main", &next, &old])?;
    assert!(lab.merge(&mut remote).is_err());
    assert_eq!(remote.suites.len(), 2);
    lab.store
        .write(|db| control::stop(db, field(&item, "id"), "停止合并"))?;
    remote.fail_send = false;
    assert!(!lab.merge(&mut remote)?);
    assert!(remote.published.is_empty());
    assert!(cleanup(&lab.store, &[])?);
    Ok(())
}

#[test]
fn one_release_per_merged_commit_requires_matching_running_manifest() -> Result<()> {
    let lab = Lab::new()?;
    lab.store.write(|db| {
        db.execute(
            "UPDATE approval_policy SET body=? WHERE kind='source'",
            [json!({"directory":lab.repo}).to_string()],
        )?;
        Ok(())
    })?;
    let a = lab.queue_project(json!("e0-self"), "壹", "壹\n")?;
    let b = lab.queue_project(json!("e0-self"), "贰", "贰\n")?;
    let mut remote = Offline::default();
    lab.merge(&mut remote)?;
    assert_eq!(remote.suites.len(), 1);
    assert_eq!(remote.published.len(), 1);
    let commit = &remote.published[0];
    assert_eq!(
        lab.count("SELECT count(*) FROM work_releases WHERE stage='building'")?,
        1
    );
    assert_eq!(
        lab.count("SELECT count(*) FROM work_items WHERE kind='rollout' AND completed_at IS NULL")?,
        2
    );
    let notified = "SELECT count(*) FROM messages WHERE text='已生效'";
    assert_eq!(lab.count(notified)?, 0);
    assert!(!cleanup(&lab.store, &[])?);
    // 在隔离库注入验包和安装交接结果，不打包、不申请签名、不启动换版。
    let manifest = json!({"commit":commit,"build":"新包","tree":"已合并的树"});
    lab.store.write(|db| {
        db.execute(
            "UPDATE work_releases SET stage='installing',manifest=? WHERE commit_id=?",
            params![manifest.to_string(), commit],
        )?;
        merge::loaded(
            db,
            &json!({"commit":"其他提交","build":"新包","tree":"已合并的树"}),
            "confirmed",
            "错误回执",
        )?;
        merge::loaded(
            db,
            &json!({"commit":commit,"build":"旧包","tree":"已合并的树"}),
            "confirmed",
            "错误回执",
        )?;
        merge::loaded(db, &manifest, "started", "仅启动")
    })?;
    assert_eq!(lab.count(notified)?, 0);
    for _ in 0..2 {
        lab.store
            .write(|db| merge::loaded(db, &manifest, "confirmed", "实际加载回执"))?;
    }
    assert_eq!(lab.count(notified)?, 2);
    for co in [a, b] {
        assert_eq!(lab.list(&co)?["merge"]["stage"], "released");
    }
    assert!(cleanup(&lab.store, &[])?);
    Ok(())
}

#[test]
#[cfg_attr(e0_replay_tests, ignore = "需要在外层独立验证命令沙箱")]
fn screenshot_waits_for_dependencies_then_reaches_only_the_verifier() -> Result<()> {
    let lab = Lab::new()?;
    let co = lab.send("核对桌面截图")?;
    let task = field(&co, "id");
    let start = lab.call(
        &co,
        "e0_work_start",
        json!({"project":lab.repo,"items":["修改界面"]}),
    )?;
    let writer = lab.dispatch(&co, &start["items"][0])?;
    let desktop = Path::new(field(&start, "worktree")).join("desktop");
    fs::create_dir_all(desktop.join("scripts"))?;
    fs::create_dir_all(desktop.join("tests"))?;
    fs::write(desktop.join("scripts/build.mjs"), "")?;
    fs::write(desktop.join("package-lock.json"), "{}")?;
    fs::write(desktop.join("tests/demo-screen.ts"), "候选界面")?;
    let args = json!({"kind":"screenshot","target":"demo-screen.ts"});
    let request = |j: &Value| {
        ensemble::prepare_call(&lab.store, field(j, "job_id"), "screen", "e0_check", &args)?.write(
            |_| Ok(()),
            |db, result| {
                if result["end_turn"] == true {
                    yield_turn(db, field(j, "job_id"), field(j, "attempt_id"))?;
                }
                Ok(())
            },
            || false,
        )
    };
    let blocked = request(&writer)?;
    assert_eq!(blocked["end_turn"], true);
    assert_eq!(lab.list(&co)?["blocked"]["code"], "dependencies");
    let resume = || {
        lab.store.write(|db| {
            db.execute("UPDATE work_blocks SET retry_at=0", [])?;
            Ok(())
        })?;
        preflight::resume(&lab.store, &AtomicBool::new(false))
    };
    assert!(!resume()?);
    assert!(lab.claim(task, "delegate").is_err());
    assert_eq!(
        lab.count("SELECT count(*) FROM events WHERE kind='work.checked'")?,
        0
    );
    assert_eq!(
        lab.count("SELECT count(*) FROM events WHERE kind='problem.opened'")?,
        1
    );
    let deps = lab.repo.join("desktop/node_modules/tsx/dist");
    fs::create_dir_all(&deps)?;
    fs::write(lab.repo.join("desktop/package-lock.json"), "{}")?;
    fs::write(
        deps.join("cli.mjs"),
        r#"
        import {mkdirSync,writeFileSync,readFileSync} from 'node:fs'
        import {join} from 'node:path'
        if(process.argv[2]!=='tests/demo-screen.ts'||readFileSync(process.argv[2],'utf8')!=='候选界面')throw Error('读取了其他版本')
        const dir=join(process.env.E0_SCREENS,'desktop')
        mkdirSync(dir,{recursive:true})
        writeFileSync(join(dir,'sample.png'),Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=','base64'))
    "#,
    )?;
    assert!(resume()?);
    assert!(!resume()?);
    assert_eq!(
        lab.count("SELECT count(*) FROM events WHERE kind='work.checked'")?,
        1
    );
    let resumed = lab.claim(task, "delegate")?;
    assert_eq!(writer["job_id"], resumed["job_id"]);
    let got = request(&resumed)?;
    assert_eq!(got["passed"], true, "{got}");
    assert_eq!(got["end_turn"], Value::Null);
    assert_eq!(got["images"].as_array().unwrap().len(), 1);
    lab.finish(&resumed, "已完成")?;
    let owner = lab.claim(task, "work_result")?;
    lab.call(&owner, "e0_verify_request", json!({"text":"看截图"}))?;
    lab.finish(&owner, "已生成")?;
    let verifier = lab.claim(task, "verify")?;
    assert!(check::images(&lab.store, field(&owner, "job_id"))?.is_empty());
    let pics = || check::images(&lab.store, field(&verifier, "job_id"));
    let files = pics()?;
    assert_eq!(files.len(), 1);
    assert_eq!(environment::digest(&files[0])?, got["images"][0]["hash"]);
    let mut selected = args.clone();
    selected["image"] = "../sample.png".into();
    assert!(lab.call(&verifier, "e0_check", selected.clone()).is_err());
    selected["image"] = "desktop/sample.png".into();
    let mut shared = lab.call(&verifier, "e0_check", selected)?;
    assert_eq!(shared["receipt"], got["receipt"]);
    check::attach(&lab.store, &mut shared, "desktop/sample.png")?;
    assert!(field(&shared, "screenshot").starts_with("data:image/png;base64,iVBOR"));
    assert_eq!(
        lab.count("SELECT count(*) FROM member_calls WHERE response LIKE '%base64,%'")?,
        0
    );
    fs::write(&files[0], "损坏的图")?;
    assert!(pics().is_err());
    Ok(())
}

#[test]
#[cfg_attr(e0_replay_tests, ignore = "需要在外层独立验证命令沙箱")]
fn reproduce_requires_the_same_case_to_fail_before_and_pass_after() -> Result<()> {
    let lab = Lab::new()?;
    let dir = lab.repo.join("e0d");
    fs::create_dir_all(dir.join("src"))?;
    fs::write(
        dir.join("Cargo.toml"),
        "[package]\nname='demo'\nversion='0.1.0'\nedition='2024'\n",
    )?;
    fs::write(
        dir.join("Cargo.lock"),
        "version = 4\n[[package]]\nname='demo'\nversion='0.1.0'\n",
    )?;
    fs::write(dir.join("src/lib.rs"), "pub const VERSION:u8=1;\n")?;
    let head = environment::commit(&lab.repo, "模拟原来的实现")?;
    environment::git(&lab.repo, &["update-ref", "refs/heads/main", &head])?;
    let co = lab.send("修复版本号")?;
    let start = lab.call(
        &co,
        "e0_work_start",
        json!({"project":lab.repo,"items":["修复"],"fix":true}),
    )?;
    let writer = lab.dispatch(&co, &start["items"][0])?;
    let dir = Path::new(field(&start, "worktree")).join("e0d");
    fs::create_dir_all(dir.join("tests"))?;
    fs::write(dir.join("src/lib.rs"), "pub const VERSION:u8=2;\n")?;
    fs::write(
        dir.join("tests/regression.rs"),
        "#[test] fn fixed(){assert_eq!(demo::VERSION,2)} #[test] fn unchanged(){}\n",
    )?;
    let run = |case: &str| {
        lab.call(
            &writer,
            "e0_check",
            json!({"kind":"reproduce","target":"regression","case":case}),
        )
    };
    let actual = run("fixed")?;
    assert_eq!(actual["passed"], true, "{actual}");
    assert_eq!(actual["reproduced"], true);
    assert_eq!(run("fixed")?["reused"], true);
    let never_failed = run("unchanged")?;
    assert_eq!(never_failed["passed"], false, "{never_failed}");
    assert_eq!(never_failed["baseline"]["passed"], true);
    assert_eq!(
        lab.count(
            "SELECT count(*) FROM work_items WHERE kind='checks' AND completed_at IS NOT NULL"
        )?,
        0
    );
    Ok(())
}

#[test]
fn merge_queue_refuses_tampering_and_conflicts_without_losing_good_work() -> Result<()> {
    let lab = Lab::new()?;
    let changed = lab.queue_change("已复核", "已复核\n")?;
    let copy = lab
        .store
        .root
        .join("trees")
        .join(field(&lab.list(&changed)?, "space"))
        .join("work");
    fs::write(copy.join("已复核"), "交回后替换\n")?;
    let first = lab.queue_change("同名", "同名甲\n")?;
    let conflicting = lab.queue_change("同名", "同名乙\n")?;
    let mut remote = Offline::default();
    assert!(lab.merge(&mut remote)?);
    assert_eq!(remote.published.len(), 1);
    assert_eq!(remote.suites, vec![vec!["同名"]]);
    assert_eq!(
        environment::git(&lab.repo, &["show", "refs/test/accepted:同名"])?,
        "同名甲"
    );
    assert_eq!(lab.list(&first)?["merge"]["stage"], "merged");
    assert_eq!(
        lab.count("SELECT count(*) FROM events WHERE kind='merge.changed'")?,
        1
    );
    for item in [changed, conflicting] {
        let list = lab.list(&item)?;
        assert_eq!(list["groups"][0]["done"], 0);
        assert!(list["merge"].is_null());
        let feedback = lab.claim(field(&item, "id"), "feedback")?;
        assert!(field(&feedback, "prompt").contains("en-1"));
    }
    assert_eq!(
        lab.count("SELECT count(*) FROM jobs WHERE kind='feedback'")?,
        2
    );
    Ok(())
}

#[test]
fn merge_queue_serializes_releases_and_stops_after_source_revocation() -> Result<()> {
    let lab = Lab::new()?;
    lab.store.write(|db| {
        db.execute(
            "UPDATE approval_policy SET body=? WHERE kind='source'",
            [json!({"directory":lab.repo}).to_string()],
        )?;
        Ok(())
    })?;
    let first = lab.queue_project(json!("e0-self"), "第一份", "第一份\n")?;
    let mut remote = Offline::default();
    lab.merge(&mut remote)?;
    let second = lab.queue_project(json!("e0-self"), "第二份", "第二份\n")?;
    assert!(!lab.merge(&mut remote)?);
    lab.store.write(|db| {
        db.execute(
            "UPDATE work_releases SET stage='awaiting' WHERE stage='building'",
            [],
        )?;
        Ok(())
    })?;
    assert!(!lab.merge(&mut remote)?);
    assert_eq!(remote.suites.len(), 1);
    lab.store.write(|db| {
        db.execute(
            "UPDATE approval_policy SET rev=rev+1 WHERE kind='source'",
            [],
        )?;
        merge::revoke(db)
    })?;
    assert_eq!(
        lab.count("SELECT count(*) FROM work_releases WHERE stage='revoked'")?,
        1
    );
    for item in [first, second] {
        assert_eq!(lab.list(&item)?["state"], "failed");
    }
    assert_eq!(
        lab.count("SELECT count(*) FROM messages WHERE text='已生效'")?,
        0
    );
    assert!(!lab.merge(&mut remote)?);
    assert_eq!(remote.published.len(), 1);
    assert!(cleanup(&lab.store, &[])?);
    Ok(())
}

#[test]
fn missing_host_proof_returns_production_once_even_when_verifier_agrees() -> Result<()> {
    let lab = Lab::new()?;
    let co = lab.send("修复问题")?;
    let task = field(&co, "id");
    let start = lab.call(
        &co,
        "e0_work_start",
        json!({"project":lab.repo,"items":["修复"],"fix":true}),
    )?;
    let en = lab.dispatch(&co, &start["items"][0])?;
    fs::write(
        Path::new(field(&start, "worktree")).join("修复"),
        "当前实现\n",
    )?;
    lab.finish(&en, "已交回")?;
    let result = lab.claim(task, "work_result")?;
    lab.call(&result, "e0_verify_request", json!({"text":"核对修复"}))?;
    lab.finish(&result, "已核对")?;
    lab.submit_verification(task)?;
    assert_eq!(lab.count("SELECT count(*) FROM work_merges")?, 0);
    assert_eq!(
        lab.count("SELECT count(*) FROM jobs WHERE kind='feedback'")?,
        1
    );
    let feedback = lab.claim(task, "feedback")?;
    assert!(field(&feedback, "prompt").contains("复现用例"));
    assert_eq!(lab.list(&co)?["groups"][0]["done"], 0);
    Ok(())
}

#[test]
fn merge_queue_revoked_project_cannot_delay_another_project() -> Result<()> {
    let lab = Lab::new()?;
    let old = lab.queue_change("撤回", "撤回\n")?;
    let other = lab._dir.path().canonicalize()?.join("另一个项目");
    environment::init(&other)?;
    lab.store.write(|db| {
        db.execute(
            "UPDATE settings SET default_grant=?",
            [json!({"roots":[other]}).to_string()],
        )?;
        Ok(())
    })?;
    let current = lab.queue_project(json!(other), "新项目", "新项目\n")?;
    let mut remote = Offline::default();
    assert!(lab.merge(&mut remote)?);
    assert_eq!(json!(remote.suites), json!([["新项目"]]));
    assert_eq!(lab.list(&old)?["state"], "failed");
    assert_eq!(lab.list(&current)?["merge"]["stage"], "merged");
    assert!(cleanup(&lab.store, &[])?);
    assert_eq!(
        lab.count("SELECT count(*) FROM events WHERE kind='work.retiring'")?,
        2
    );
    Ok(())
}

#[test]
fn merge_queue_waits_only_for_the_candidate_with_missing_dependencies() -> Result<()> {
    let lab = Lab::new()?;
    let first = lab.queue_change("package.json", "{\"name\":\"package.json\"}\n")?;
    let next = lab.queue_change("其他", "其他\n")?;
    let mut remote = Offline::default();
    assert!(lab.merge(&mut remote)?);
    assert_eq!(json!(remote.suites), json!([["其他"]]));
    assert_eq!(lab.list(&first)?["blocked"]["code"], "dependencies");
    assert_eq!(lab.list(&next)?["merge"]["stage"], "merged");
    assert!(!lab.merge(&mut remote)?);
    assert_eq!(
        lab.count("SELECT count(*) FROM problems WHERE state='blocked'")?,
        1
    );
    Ok(())
}
