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
    assert!(lab.finish(&resume, "已交候选，正在独立验证")?.is_none());
    let list = lab.list(&co)?;
    assert_eq!(list["groups"][2]["items"][0]["proof"], "");
    assert_eq!(list["groups"][2]["done"], 1);
    assert!(list["ledger"]["first_reply_ms"].is_null());
    assert_eq!(lab.count("SELECT count(*) FROM jobs WHERE kind='feedback' AND state='queued' AND prompt LIKE '%独立验证%'")?,1);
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
    let workspace = lab
        .store
        .read(|db| view::read(db, &json!({"scope":"workspace"})))?;
    let flow = &workspace["canvas"]["active"][0];
    assert_eq!(flow["task_id"], task);
    assert_eq!(flow["title"], "修复 e0 界面");
    assert_eq!(flow["group_ids"], json!([group]));
    assert!(flow["assigned_at"].is_i64());
    assert!(
        flow["people"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["group_id"] == group)
    );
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
    assert!(lab.finish(&resumed, "正在跟进")?.is_none());
    assert_eq!(
        lab.count("SELECT count(*) FROM messages WHERE kind='answer'")?,
        0
    );
    let next = lab.claim(task, "feedback")?;
    lab.call(&next, "e0_verify_request", json!({"text":"核对修复"}))?;
    lab.finish(&next, "已交验证")?;
    lab.submit_verification(task)?;
    // 该夹具没有复现用例。独立验证赞成也不能产生正式回复。
    assert_eq!(
        lab.count("SELECT count(*) FROM messages WHERE kind='answer'")?,
        0
    );
    assert_eq!(
        lab.count("SELECT count(*) FROM jobs WHERE kind='group_result'")?,
        1
    );
    assert_eq!(lab.count("SELECT count(*) FROM jobs WHERE kind='feedback' AND state='queued' AND prompt LIKE '%复现用例%'")?,1);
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
        self.store.write(|db| event(db,"receipt",task,field(&verifier,"worker"),json!({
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
    lab.store
        .write(|db| complete(db, task, "reply", "不存在的消息编号"))?;
    assert!(!cleanup(&lab.store, &[])?);
    assert!(file.is_file());
    lab.store.write(|db| complete(db, task, "reply", &reply))?;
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
    lab.verify(&result)?;
    let final_list = lab.list(&co)?;
    assert_eq!(final_list["state"], "waiting");
    assert_eq!(final_list["merge"]["stage"], "queued");
    let reply = lab.store.read(|db| {
        one(
            db,
            "SELECT reply_to FROM messages WHERE id=?",
            [field(&final_list["groups"][2]["items"][0], "proof")],
        )
    })?;
    assert_eq!(reply["reply_to"], final_list["source"]);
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
        lab.count("SELECT count(*) FROM events WHERE kind='problem.blocked'")?,
        1
    );
    assert_eq!(
        lab.count("SELECT count(*) FROM events WHERE kind='problem.opened'")?,
        0
    );
    assert_eq!(
        lab.count("SELECT count(*) FROM jobs WHERE kind IN ('verify','delegate')")?,
        0
    );
    let problems = lab.store.read(crate::problems::list)?;
    assert_eq!(problems[0]["reproduce"], "临时目录无法写入");
    assert!(field(&problems[0], "action").contains("/private/tmp"));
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
        "[package]\nname='sample'\nversion='0.1.0'\nedition='2024'\n[dependencies]\nitoa='1'\n",
    )?;
    // 依赖取宿主自己锁定的版本，离线也一定在本机。
    fs::write(
        dir.join("Cargo.lock"),
        "version = 4\n[[package]]\nname='sample'\nversion='0.1.0'\ndependencies=['itoa']\n\
        [[package]]\nname='itoa'\nversion='1.0.19'\nsource='registry+https://github.com/rust-lang/crates.io-index'\n\
        checksum='3bd1574e617a9a6c1f8f8181bd7e841e1f20e4277607ef28945765188d6284d4'\n",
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
    let row = lab.store.read(|db| check::source(db, field(&co, "id")))?;
    let cache = check::build_cache(&lab.store, &row, "check")?;
    let dependency = || -> Result<std::time::SystemTime> {
        for entry in fs::read_dir(cache.join("debug/deps"))? {
            let name = entry?.file_name();
            let name = name.to_string_lossy();
            if name.starts_with("libitoa-") && name.ends_with(".rlib") {
                return Ok(fs::metadata(cache.join("debug/deps").join(&*name))?.modified()?);
            }
        }
        anyhow::bail!("缓存里没有依赖的编译产物")
    };
    let first = check("selected")?;
    assert_eq!(first["passed"], true, "{first}");
    let built = dependency()?;
    assert_eq!(check("selected")?["reused"], true);
    // 每次检查换一个临时目录，依赖仍沿用第一次的编译结果。
    let miss = check("absent")?;
    assert_eq!(miss["passed"], false, "{miss}");
    assert_eq!(miss["matched"], false);
    assert_eq!(dependency()?, built, "换了检查目录后依赖被重新编译");
    // 编译器和链接器直接用工具链里的，不经过 xcrun 外壳。
    assert!(!field(&first, "stderr").contains("xcrun"), "{first}");
    let ledger = &lab.list(&co)?["ledger"];
    assert_eq!(ledger["checks_run"], 2);
    assert_eq!(ledger["checks_reused"], 1);
    assert!(!dir.join("target").exists());
    Ok(())
}

use crate::kernel::merge;
use std::sync::atomic::AtomicBool;

fn report_regression(db: &Connection, step: &str) -> Result<()> {
    let task = ingress::new_task(db, "", "human", "", "替身原任务")?;
    let receipt = event(db, "receipt", &task, "host", json!({}))?;
    crate::problems::collect(db, "regression", &receipt, 1, step)?;
    Ok(())
}

impl Lab {
    fn open_problem(&self) -> Result<()> {
        self.store.write(|db| {
            for _ in 0..2 {
                report_regression(db, "follow")?;
            }
            db.execute(
                "UPDATE approval_policy SET body=? WHERE kind='source'",
                [json!({"directory":self.repo}).to_string()],
            )?;
            Ok(())
        })
    }

    fn start_repair(&self) -> Result<Value> {
        assert!(crate::improve::advance(
            &self.store,
            &AtomicBool::new(false)
        )?);
        let row = self.store.read(|db| {
            one(
                db,
                "SELECT t.id,t.group_id FROM tasks t JOIN work_lists l ON l.task_id=t.id
            WHERE t.origin='improvement' AND t.state='queued'",
                [],
            )
        })?;
        let group = field(&row, "group_id");
        environment::init(&environment::work(&self.store.root, group))?;
        self.store
            .write(|db| ensemble::prepared(db, &self.store.root, group))?;
        self.claim(field(&row, "id"), "work_fix")
    }
}

const REPAIRS_V8: &str = concat!(
    include_str!("../../tests/fixtures/repairs-schema.sql"),
    include_str!("../../tests/fixtures/repairs-v8.sql"),
);

#[test]
fn improvement_upgrade_retires_old_runs_and_requeues_once() -> Result<()> {
    let mut lab = Lab::new()?;
    lab.store.write(|db| {
        db.execute_batch(REPAIRS_V8)?;
        db.execute(
            "UPDATE approval_policy SET body=? WHERE kind='source'",
            [json!({"directory":lab.repo}).to_string()],
        )?;
        Ok(())
    })?;
    // 正式换版核对失败时，作废回执、收群、提议和删表必须随交接一起回滚。
    let interrupted: Result<()> = lab.store.write(|db| {
        crate::record::migrate(db)?;
        anyhow::bail!("替身交接中断")
    });
    assert_eq!(interrupted.unwrap_err().to_string(), "替身交接中断");
    assert_eq!(lab.count("PRAGMA user_version")?, 8);
    assert_eq!(
        lab.count("SELECT count(*) FROM proposals WHERE state='pending'")?,
        3
    );
    assert_eq!(
        lab.count("SELECT count(*) FROM tasks WHERE state='stopped'")?,
        0
    );
    assert_eq!(
        lab.count("SELECT count(*) FROM sqlite_schema WHERE name='permanent_rerun'")?,
        1
    );

    lab.store = Store::create(&lab.store.root)?;
    assert_eq!(lab.count("PRAGMA user_version")?, 9);
    assert_eq!(lab.count("SELECT count(*) FROM sqlite_schema WHERE name GLOB 'improvement_*' OR name='permanent_rerun'")?, 0);
    assert_eq!(
        lab.count("SELECT count(*) FROM pragma_foreign_key_check")?,
        0
    );
    assert_eq!(
        lab.count("SELECT count(*) FROM tasks WHERE state='stopped'")?,
        2
    );
    assert_eq!(
        lab.count("SELECT count(*) FROM jobs WHERE state='stopped'")?,
        1
    );
    assert_eq!(
        lab.count("SELECT count(*) FROM group_lifecycle WHERE close_requested=1")?,
        2
    );
    assert_eq!(
        lab.count("SELECT count(*) FROM problems WHERE state='open'")?,
        6
    );
    assert_eq!(
        lab.count("SELECT count(*) FROM problems WHERE id='ended' AND state='unresolved'")?,
        1
    );
    assert_eq!(lab.count("SELECT count(*) FROM proposals WHERE id='pending' AND state='invalidated' AND resolved_at IS NOT NULL")?, 1);
    assert_eq!(
        lab.count("SELECT count(*) FROM proposals WHERE id='approved' AND state='applied'")?,
        1
    );
    assert_eq!(lab.count("SELECT count(*) FROM release_permits")?, 0);
    assert_eq!(lab.count("SELECT count(*) FROM work_lists")?, 0);
    let writer = lab.start_repair()?;
    assert_eq!(lab.list(&writer)?["mode"], "fix");
    lab.store = Store::create(&lab.store.root)?;
    assert!(!crate::improve::needed(&lab.store)?);
    assert_eq!(lab.count("SELECT count(*) FROM work_lists")?, 1);
    assert_eq!(lab.count("SELECT count(*) FROM events WHERE kind='improvement.stopped' AND json_extract(data,'$.stage')='cancelled'")?, 6);
    Ok(())
}

#[test]
fn improvement_upgrade_preserves_checklists_observations_and_release_permits() -> Result<()> {
    let mut lab = Lab::new()?;
    let package = json!({"build":"清单候选"});
    lab.store.write(|db| {
        db.execute_batch(REPAIRS_V8)?;
        // 观察中、已退步待建回退、已建回退、待签换版和已获准换版均不属于旧运行。
        for (id,state,mode,task) in [
            ("observed","observing","fix","done"), ("due","open","fix","done"),
            ("rollback","open","code","queued"), ("awaiting","checking","fix","waiting"),
            ("ready","checking","fix","waiting"),
        ] {
            db.execute("INSERT INTO problems VALUES(?1,?1,'regression','follow','watch','watch',2,1,?2,'e0-self',1,1)",params![id,state])?;
            let list = ingress::new_task(db, "e0-self", "improvement", id, id)?;
            db.execute("UPDATE tasks SET state=? WHERE id=?",params![task,list])?;
            db.execute("INSERT INTO work_lists(task_id,flow_id,source,mode,project,created_at)
                SELECT id,flow_id,source,?,'e0-self',1 FROM tasks WHERE id=?",params![mode,list])?;
            if task=="done" {
                db.execute("INSERT INTO work_observations(issue,list_id,signal,adopted,since,baseline)
                    VALUES(?,?,'watch',1,1,'{}')",params![id,list])?;
            }
            if task=="waiting" {
                db.execute("INSERT INTO work_merges(list_id,rev,space,project,candidate,tree_hash,queued_at,stage,merged)
                    VALUES(?,1,'','e0-self','','',1,'merged',?)",params![list,id])?;
            }
        }
        db.execute("INSERT INTO work_releases VALUES('awaiting',1,'awaiting','{}','batch',1),('ready',1,'ready',?,'merge',1)",[package.to_string()])?;
        crate::approval::permit(db,&package,"merge")?;
        Ok(())
    })?;
    let snapshot = |db: &Connection| -> Result<_> {
        Ok((
            query(db, "SELECT * FROM work_lists", [])?,
            query(
                db,
                "SELECT t.*,p.state issue FROM tasks t JOIN problems p ON t.source=p.id",
                [],
            )?,
            query(db, "SELECT * FROM work_observations", [])?,
            query(db, "SELECT * FROM work_merges", [])?,
            query(db, "SELECT * FROM work_releases", [])?,
            query(
                db,
                "SELECT * FROM proposals WHERE id IN ('manual','batch')",
                [],
            )?,
        ))
    };
    let before = lab.store.read(snapshot)?;
    lab.store = Store::create(&lab.store.root)?;
    assert_eq!(lab.store.read(snapshot)?, before);
    assert_eq!(lab.count("SELECT count(*) FROM release_permits")?, 1);
    lab.store
        .read(|db| crate::approval::check_release(db, &json!({"build":build()}), &package))?;
    assert!(!crate::improve::needed(&lab.store)?);

    let rt = crate::runtime::Runtime::new(lab.store, Default::default())?;
    let status = || crate::api::handle(&rt, "status", &Value::Null);
    assert_eq!(status()?["exchange_ready"], 1);
    rt.store.write(|db| {
        db.execute("DELETE FROM release_permits WHERE proposal='merge'", [])?;
        Ok(())
    })?;
    assert_eq!(status()?["exchange_ready"], 0);
    let view = crate::api::handle(&rt, "view.read", &json!({"scope":"workspace"}))?;
    assert!(view.get("improvement").is_none());
    assert!(
        view["problems"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["id"] == "unsigned" && p["state"] == "open")
    );
    assert_eq!(view["problem_signals"].as_array().unwrap().len(), 7);
    Ok(())
}

#[test]
fn improvement_starts_one_host_list_from_main_and_yields_to_people() -> Result<()> {
    let lab = Lab::new()?;
    lab.open_problem()?;
    let stop = AtomicBool::new(false);
    let question = lab.send("请先回答这个问题")?;
    assert!(!crate::improve::needed(&lab.store)?);
    assert!(!crate::improve::advance(&lab.store, &stop)?);
    lab.finish(&question, "已回答")?;
    let writer = lab.start_repair()?;
    let task = field(&writer, "id");
    let group = field(&writer, "group_id");
    let list = lab.list(&writer)?;
    assert_eq!(list["project"], "e0-self");
    assert_eq!(list["mode"], "fix");
    assert_eq!(
        list["base"],
        environment::git(&lab.repo, &["rev-parse", "main"])?
    );
    let work = environment::candidate(&lab.store.root, &writer);
    assert_eq!(fs::read_to_string(work.join("界面.txt"))?, "基线");
    assert!(!work.join("未提交.txt").exists());
    assert_eq!(parsed(field(&writer, "grants"))["roots"], json!([]));
    assert_eq!(writer["worker"], format!("{group}-en-1"));
    assert!(
        lab.call(&writer, "e0_verify_request", json!({"text":"尝试自行复核"}))
            .is_err()
    );
    let groups = &list["groups"];
    assert_eq!(groups[0]["items"][0]["title"], "修复：跟进功能回归");
    assert_eq!(groups[0]["items"][0]["owner"], writer["worker"]);
    assert_eq!(groups[0]["items"][0]["id"], writer["work_item"]);
    assert_eq!(groups[1]["total"], 3);
    assert_eq!(groups[1]["done"], 1);
    assert_eq!(groups[2]["total"], 1);
    assert_eq!(groups[2]["items"][0]["kind"], "rollout");
    assert_eq!(groups[3]["total"], 2);
    let view = lab
        .store
        .read(|db| view::read(db, &json!({"scope":"workspace"})))?;
    let card = &view["canvas"]["active"][0];
    assert_eq!(card["task_id"], task);
    assert_eq!(card["origin"], "improvement");
    assert_eq!(card["title"], "修复：跟进功能回归");
    assert_eq!(card["goal"], "改进 e0");
    assert_eq!(card["group_ids"], json!([group]));
    assert_eq!(card["people"][0]["id"], writer["worker"]);
    assert!(card["message_id"].is_null());
    let links = &view["canvas"]["issue_lists"];
    assert_eq!(links[0]["issue_id"], list["source"]);
    assert_eq!(links[0]["task_id"], task);
    assert_eq!(links[0]["title"], card["title"]);
    lab.store.write(|db| {
        report_regression(db, "delivery")?;
        report_regression(db, "delivery")
    })?;
    assert!(!crate::improve::needed(&lab.store)?);
    assert!(!crate::improve::advance(&lab.store, &stop)?);
    lab.store.write(|db| control::stop(db, task, "停止修复"))?;
    assert!(cleanup(&lab.store, &[])?);
    assert!(!work.exists());
    assert_eq!(
        lab.count("SELECT count(*) FROM problems WHERE state='unresolved'")?,
        1
    );
    assert_eq!(
        lab.count("SELECT count(*) FROM group_lifecycle WHERE close_requested=1")?,
        1
    );
    assert!(crate::improve::needed(&lab.store)?);
    Ok(())
}

#[test]
fn improvement_source_revocation_stops_the_writer_and_reopens_the_issue() -> Result<()> {
    let lab = Lab::new()?;
    lab.open_problem()?;
    let writer = lab.start_repair()?;
    let work = environment::candidate(&lab.store.root, &writer);
    lab.store.write(|db| {
        let input =
            json!({"kind":"source","value":{"directory":""},"reason":"撤销替身授权","rev":1});
        assert_eq!(
            crate::approval::request(db, &lab.store.root, "approval.propose", &input)?["applied"],
            true
        );
        assert!(!queue::current(
            db,
            field(&writer, "job_id"),
            field(&writer, "attempt_id")
        )?);
        Ok(())
    })?;
    assert_eq!(lab.list(&writer)?["state"], "stopped");
    assert_eq!(
        lab.count("SELECT count(*) FROM problems WHERE state='open'")?,
        1
    );
    assert!(!crate::improve::needed(&lab.store)?);
    assert!(cleanup(&lab.store, &[])?);
    assert!(!work.exists());
    Ok(())
}

#[test]
fn improvement_without_a_change_waits_for_new_evidence() -> Result<()> {
    let lab = Lab::new()?;
    lab.open_problem()?;
    let writer = lab.start_repair()?;
    let job = field(&writer, "job_id");
    let text = "没有写出可复现的用例";
    assert!(queue::return_native(&lab.store, &writer, text)?);
    lab.store.write(|db| {
        assert!(!ensemble::finish(db, &lab.store.root, job, text)?);
        assert!(!queue::delivered(db, job, field(&writer, "attempt_id"))?);
        report_regression(db, "follow")
    })?;
    assert_eq!(lab.list(&writer)?["state"], "failed");
    assert_eq!(
        lab.count("SELECT count(*) FROM jobs WHERE state='queued'")?,
        0
    );
    assert!(!crate::improve::needed(&lab.store)?);
    lab.store.write(|db| report_regression(db, "follow"))?;
    assert!(crate::improve::needed(&lab.store)?);
    Ok(())
}

#[test]
fn improvement_targeted_checks_yield_and_goal_revision_restarts_from_the_issue() -> Result<()> {
    let lab = Lab::new()?;
    lab.open_problem()?;
    let writer = lab.start_repair()?;
    let dir = environment::candidate(&lab.store.root, &writer).join("e0d/src");
    fs::create_dir_all(&dir)?;
    fs::write(dir.join("checklist.rs"), "// 替身改动\n")?;
    lab.finish(&writer, "交回手头的改动")?;
    assert!(check::due(&lab.store)?);
    let question = lab.send("先处理前台工作")?;
    assert!(!check::due(&lab.store)?);
    lab.finish(&question, "已处理")?;
    assert!(check::due(&lab.store)?);
    lab.store.write(|db| {
        control::apply(
            db,
            &lab.store.root,
            &json!({"action":"goal","id":"e0-self","rev":1,"text":"按新目标修复跟进问题"}),
        )?;
        Ok(())
    })?;
    assert_eq!(lab.list(&writer)?["state"], "stopped");
    assert!(!check::due(&lab.store)?);
    let retry = lab.start_repair()?;
    assert_eq!(retry["source"], writer["source"]);
    assert_eq!(retry["goal_rev"], 2);
    assert_ne!(retry["worktree"], writer["worktree"]);
    assert_eq!(
        lab.count("SELECT count(*) FROM jobs WHERE kind='reconsider'")?,
        0
    );
    Ok(())
}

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
        // 这里的样本文件没有对应规则，入队时只有提交号，不能提前确认检查或回复。
        assert_eq!(waiting["groups"][2]["done"], 1);
        assert_eq!(waiting["groups"][2]["items"][0]["proof"], "");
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
    remote: Option<PathBuf>,
    fail_send: bool,
    lost_ack: bool,
}

impl merge::Backend for Offline {
    fn main(&mut self, source: &Path, repo: &Path) -> Result<(String, String)> {
        let source = self.remote.as_deref().unwrap_or(source);
        let reference = if self.remote.is_some() || self.published.is_empty() {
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
            for file in files.lines() {
                // 撤销提交可能删除文件，两棵树都没有该路径也是一致。
                assert_eq!(
                    environment::git(repo, &["ls-tree", rev, "--", file])?,
                    environment::git(repo, &["ls-tree", field(row, "candidate"), "--", file])?,
                    "合并结果没有保留候选文件 {file}"
                );
                batch.push(file.to_owned());
            }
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
        let (destination, reference) = match &self.remote {
            Some(path) => (path.as_path(), "refs/heads/main"),
            None => (source, "refs/test/accepted"),
        };
        environment::git(
            destination,
            &["bundle", "unbundle", bundle.to_str().unwrap()],
        )?;
        environment::git(destination, &["update-ref", reference, commit])?;
        self.published.push(commit.to_owned());
        ensure!(!self.lost_ack, "模拟已收到但未确认");
        Ok(())
    }
}

impl Lab {
    // 只用无依赖的小仓库，基线和候选由宿主跑同一条具名测试。
    fn repair_project(&self, module: &str) -> Result<Value> {
        let dir = self.repo.join("e0d");
        fs::create_dir_all(dir.join("src/kernel"))?;
        fs::write(
            dir.join("Cargo.toml"),
            "[package]\nname='repair'\nversion='0.1.0'\nedition='2024'\n",
        )?;
        fs::write(
            dir.join("Cargo.lock"),
            "version = 4\n[[package]]\nname='repair'\nversion='0.1.0'\n",
        )?;
        fs::write(
            dir.join("src/lib.rs"),
            format!("#[path=\"{module}\"] mod behavior;\npub use behavior::VALUE;\n"),
        )?;
        fs::write(dir.join("src").join(module), "pub const VALUE:u8=1;\n")?;
        let head = environment::commit(&self.repo, "修复前的主线")?;
        environment::git(&self.repo, &["update-ref", "refs/heads/main", &head])?;
        self.open_problem()?;
        self.start_repair()
    }

    fn submit_repair(&self, writer: &Value, module: &str, fails_before: bool) -> Result<Value> {
        let work = environment::candidate(&self.store.root, writer).join("e0d");
        fs::create_dir_all(work.join("tests"))?;
        let condition = if fails_before {
            "repair::VALUE == 2"
        } else {
            "repair::VALUE > 0"
        };
        fs::write(
            work.join("tests/regression.rs"),
            format!("#[test] fn fixed(){{assert!({condition})}}\n"),
        )?;
        fs::write(work.join("src").join(module), "pub const VALUE:u8=2;\n")?;
        let check = self.call(
            writer,
            "e0_check",
            json!({"kind":"reproduce","target":"regression","case":"fixed"}),
        )?;
        assert_eq!(check["passed"], fails_before, "{check}");
        assert!(self.finish(writer, "修改跟进行为并交回复现用例")?.is_none());
        let task = field(writer, "id");
        self.submit_verification(task)?;
        Ok(check)
    }
}

#[test]
fn improvement_rejects_a_passing_baseline_and_returns_to_the_engineer() -> Result<()> {
    let lab = Lab::new()?;
    let writer = lab.repair_project("follow.rs")?;
    let result = lab.submit_repair(&writer, "follow.rs", false)?;
    assert_eq!(result["baseline"]["passed"], true);
    let list = lab.list(&writer)?;
    assert!(
        list["groups"][1]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["kind"] == "reproduce" && r["completed_at"].is_null())
    );
    assert!(list["merge"].is_null());
    assert_eq!(
        lab.count("SELECT count(*) FROM work_reviews WHERE verdict='supported'")?,
        1
    );
    assert_eq!(lab.count("SELECT count(*) FROM goal_memory")?, 0);
    let retry = lab.claim(field(&writer, "id"), "work_fix")?;
    assert_eq!(retry["worker"], writer["worker"]);
    assert_eq!(retry["work_item"], writer["work_item"]);
    assert_eq!(retry["worktree"], writer["worktree"]);
    assert!(field(&retry, "prompt").contains("reproduce"));
    Ok(())
}

fn merged_repair(module: &str, protected: bool) -> Result<(Lab, Offline, Value)> {
    let lab = Lab::new()?;
    let writer = lab.repair_project(module)?;
    let task = field(&writer, "id");
    let checked = lab.submit_repair(&writer, module, true)?;
    let queued = lab.list(&writer)?;
    assert_eq!(queued["merge"]["stage"], "queued", "{queued}");
    assert_eq!(checked["baseline"]["base"], queued["base"]);
    assert_eq!(checked["reproduced"], true);
    assert_ne!(checked["baseline"]["exit_code"], 0);
    assert_eq!(queued["groups"][0]["done"], 1);
    assert_eq!(queued["groups"][2]["done"], 0);
    assert_eq!(lab.count("SELECT count(*) FROM messages")?, 0);
    let human = lab.queue_project(json!("e0-self"), "人工改动", "前台候选\n")?;
    let repo = lab._dir.path().join("remote.git");
    environment::git(
        &lab.repo,
        &[
            "clone",
            "--bare",
            "--no-hardlinks",
            "--single-branch",
            "-b",
            "main",
            ".",
            repo.to_str().unwrap(),
        ],
    )?;
    let mut remote = Offline {
        remote: Some(repo.clone()),
        ..Default::default()
    };
    if protected {
        // 让修复排在批内第一位，整批提交就不是待撤销的合并节点。
        let _lock = merge::locked(&lab.store)?.unwrap();
        let mut items = merge::prepared(&lab.store)?;
        items.reverse();
        assert_eq!(items[0]["list_id"], task);
        assert!(merge::process(
            &lab.store,
            &AtomicBool::new(false),
            &mut remote,
            &items
        )?);
    } else {
        assert!(lab.merge(&mut remote)?);
    }
    assert_eq!(remote.suites.len(), 1);
    assert_eq!(remote.published.len(), 1);
    let commit = environment::git(&repo, &["rev-parse", "refs/heads/main"])?;
    assert_eq!(commit, remote.published[0]);
    assert_eq!(
        environment::git(&repo, &["show", "main:人工改动"])?,
        "前台候选"
    );
    assert_eq!(
        environment::git(&repo, &["show", &format!("main:e0d/src/{module}")])?,
        "pub const VALUE:u8=2;"
    );
    assert_eq!(
        environment::git(&lab.repo, &["rev-parse", "main"])?,
        queued["base"]
    );
    assert_eq!(lab.list(&human)?["merge"]["merged"], commit);
    assert_eq!(lab.list(&writer)?["merge"]["merged"], commit);
    assert_eq!(
        lab.count(
            "SELECT count(*) FROM goal_memory m JOIN events e ON m.verification=e.id
        WHERE m.goal_id='e0-self' AND e.kind='verification.submitted' AND m.verdict='supported'"
        )?,
        1
    );
    assert!(!cleanup(&lab.store, &[])?);
    let row = lab
        .store
        .read(|db| one(db, "SELECT * FROM work_releases WHERE stage='building'", []))?;
    let manifest = json!({"commit":commit,"tree":environment::git(&repo,&["rev-parse","main^{tree}"])?,"build":"替身包"});
    merge::packaged(&lab.store, &row, &repo, field(&queued, "base"), &manifest)?;
    let pending = "SELECT count(*) FROM proposals WHERE kind='kernel' AND state='pending'";
    if protected {
        assert_eq!(lab.count(pending)?, 1);
        assert_eq!(
            lab.count(
                "SELECT count(*) FROM work_releases r JOIN proposals p ON r.proposal=p.id
            WHERE r.stage='awaiting' AND json_extract(p.change,'$.after.commit')=r.commit_id
            AND instr(json_extract(p.change,'$.diff'),'e0d/src/kernel/')>0"
            )?,
            1
        );
        assert_eq!(lab.count("SELECT count(*) FROM release_permits")?, 0);
        assert_eq!(lab.list(&writer)?["groups"][2]["done"], 0);
    } else {
        assert_eq!(lab.count(pending)?, 0);
        assert_eq!(lab.count("SELECT count(*) FROM work_releases r JOIN release_permits p ON p.proposal=r.proposal WHERE r.stage='ready'")?,1);
        lab.confirm_release(&manifest)?;
        let done = lab.list(&writer)?;
        assert_eq!(done["state"], "done");
        assert_eq!(done["merge"]["stage"], "released");
        assert!(
            done["groups"]
                .as_array()
                .unwrap()
                .iter()
                .all(|g| g["done"] == g["total"])
        );
        assert_eq!(done["ledger"]["packages"], 1);
        assert!(done["ledger"]["first_reply_ms"].is_null());
        assert_eq!(
            lab.count("SELECT count(*) FROM messages WHERE text='已生效'")?,
            1
        );
        assert_eq!(
            lab.count("SELECT count(*) FROM problems WHERE state='observing'")?,
            1
        );
    }
    assert!(
        lab.store
            .read(|db| query(db, "SELECT id FROM messages WHERE task_id=?", [task]))?
            .is_empty()
    );
    Ok((lab, remote, manifest))
}

#[test]
fn improvement_batches_with_human_work_and_releases_without_a_reply() -> Result<()> {
    merged_repair("follow.rs", false).map(|_| ())
}

#[test]
fn improvement_kernel_change_requires_signature_for_the_pushed_batch() -> Result<()> {
    let (lab, _, manifest) = merged_repair("kernel/follow.rs", true)?;
    let rollout = |db: &Connection| -> Result<Value> {
        let workspace = view::read(db, &json!({"scope":"workspace"}))?;
        let flow = workspace["canvas"]["active"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["origin"] == "improvement")
            .unwrap();
        assert_eq!(flow["merge"], "merged");
        assert!(flow["pushed_at"].is_i64());
        Ok(flow["rollout"].clone())
    };
    lab.store.write(|db| {
        assert_eq!(rollout(db)?, "awaiting");
        // 替身已确认，桌面还没关窗，换版队列仍停在 awaiting。
        let row = one(
            db,
            "SELECT proposal FROM work_releases WHERE stage='awaiting'",
            [],
        )?;
        let proposal = field(&row, "proposal");
        db.execute(
            "UPDATE proposals SET state='applied' WHERE id=?",
            [proposal],
        )?;
        crate::approval::permit(db, &manifest, proposal)?;
        assert_eq!(rollout(db)?, "ready");
        Ok(())
    })
}

impl Lab {
    fn confirm_release(&self, manifest: &Value) -> Result<()> {
        self.store.write(|db| {
            assert_eq!(db.execute("UPDATE work_releases SET stage='installing' WHERE stage='ready' AND commit_id=?",
                [field(manifest,"commit")])?,1);
            db.execute("DELETE FROM release_permits", [])?;
            let receipt=event(db,"version.loaded","","host",json!({"manifest":manifest}))?;
            merge::loaded(db,manifest,"confirmed",&receipt)
        })?;
        assert!(cleanup(&self.store, &[])?);
        Ok(())
    }

    fn advance_main(&self, remote: &mut Offline, file: &str, content: &str) -> Result<String> {
        let dir = self._dir.path().join("后续主线");
        environment::git(
            &self.repo,
            &[
                "clone",
                "--no-hardlinks",
                remote.remote.as_ref().unwrap().to_str().unwrap(),
                dir.to_str().unwrap(),
            ],
        )?;
        fs::write(dir.join(file), content)?;
        let latest = environment::commit(&dir, "换版后人工又前进一次")?;
        remote.remote = Some(dir);
        Ok(latest)
    }

    fn observe(&self, remote: &mut Offline) -> Result<bool> {
        crate::improve::advance_with(&self.store, &AtomicBool::new(false), remote)
    }

    fn rollback(&self, remote: &mut Offline) -> Result<Value> {
        assert!(crate::improve::needed(&self.store)?);
        assert!(self.observe(remote)?);
        assert!(!crate::improve::needed(&self.store)?);
        let task=self.store.read(|db| one(db,
            "SELECT t.id,t.group_id,t.title,t.source,t.worktree FROM tasks t JOIN work_lists l ON l.task_id=t.id
                JOIN problems p ON p.id=t.source AND p.state='open'
                WHERE t.origin='improvement' AND l.mode='code' AND t.state='queued'",[]))?;
        assert_eq!(task["title"], "回退：跟进功能回归");
        let list = self.list(&task)?;
        assert_eq!(list["groups"][0]["items"][0]["title"], task["title"]);
        assert_eq!(list["groups"][0]["items"][0]["owner"], "host");
        assert_eq!(list["groups"][0]["done"], 1);
        assert_eq!(list["groups"][2]["total"], 1);
        assert_eq!(list["groups"][2]["items"][0]["kind"], "rollout");
        assert_eq!(list["groups"][2]["done"], 0);
        assert_ne!(list["candidate"], "");
        assert!(list["merge"].is_null());
        assert_eq!(
            self.count("SELECT count(*) FROM events WHERE kind='improvement.regressed'")?,
            1
        );
        assert_eq!(self.count("SELECT count(*) FROM work_observations")?, 0);
        let group = field(&task, "group_id");
        environment::init(&environment::work(&self.store.root, group))?;
        self.store
            .write(|db| ensemble::prepared(db, &self.store.root, group))?;
        Ok(task)
    }

    fn merge_rollback(&self, remote: &mut Offline, task: &Value, before: &Value) -> Result<Value> {
        self.submit_verification(field(task, "id"))?;
        assert_eq!(self.list(task)?["merge"]["stage"], "queued");
        assert!(self.merge(remote)?);
        assert_eq!(remote.suites.len(), 2);
        assert_eq!(
            self.count("SELECT count(*) FROM goal_memory WHERE goal_id='e0-self'")?,
            1
        );
        let repo = remote.remote.as_ref().unwrap();
        let row = self
            .store
            .read(|db| one(db, "SELECT * FROM work_releases WHERE stage='building'", []))?;
        let manifest = json!({"commit":row["commit_id"],"tree":environment::git(repo,&["rev-parse","main^{tree}"])?,"build":"替身回退包"});
        assert_eq!(
            manifest["commit"],
            environment::git(repo, &["rev-parse", "main"])?
        );
        merge::packaged(&self.store, &row, repo, field(before, "commit"), &manifest)?;
        Ok(manifest)
    }
}

#[test]
fn improvement_recurrence_reverts_only_the_repair_on_remote_main() -> Result<()> {
    let (mut lab, mut remote, manifest) = merged_repair("follow.rs", false)?;
    // 同版重启、其他问题均不回退。该批已在远端，授权工作副本仍停在修复前。
    lab.store.write(|db| {
        event(
            db,
            "version.loaded",
            "",
            "host",
            json!({"manifest":manifest}),
        )?;
        report_regression(db, "reply")
    })?;
    assert!(!lab.observe(&mut remote)?);
    assert!(!crate::improve::needed(&lab.store)?);
    let latest = lab.advance_main(&mut remote, "后续改动", "后来的提交")?;

    let waiting = lab.send("先处理前台")?;
    lab.store.write(|db| report_regression(db, "follow"))?;
    assert!(crate::improve::needed(&lab.store)?);
    assert!(!lab.observe(&mut remote)?);
    assert!(!crate::improve::needed(&lab.store)?);
    assert_eq!(lab.count("SELECT count(*) FROM work_observations o JOIN problems p ON p.id=o.issue WHERE p.state='open'")?,1);
    lab.finish(&waiting, "已经回答")?;
    lab.store = Store::create(&lab.store.root)?;
    let task = lab.rollback(&mut remote)?;
    let list = lab.list(&task)?;
    assert_eq!(list["base"], latest);
    // 前一天的修复已收群，观察行也已删除。按问题仍能打开原清单和本次回退。
    lab.store.write(|db| {
        db.execute("UPDATE tasks SET updated_at=updated_at-172800000 WHERE origin='improvement' AND state='done'", [])?;
        Ok(())
    })?;
    let workspace = lab
        .store
        .read(|db| view::read(db, &json!({"scope":"workspace"})))?;
    let canvas = &workspace["canvas"];
    let links = canvas["issue_lists"].as_array().unwrap();
    assert_eq!(links.len(), 2);
    assert!(links.iter().all(|l| l["issue_id"] == task["source"]));
    assert_eq!(links[0]["task_id"], task["id"]);
    assert_eq!(canvas["active"][0]["group_ids"], json!([task["group_id"]]));
    assert!(canvas["active"][0]["assigned_at"].is_null());
    let repair = &links[1]["task_id"];
    assert!(
        !canvas["finished"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["task_id"] == *repair)
    );
    let archived = lab
        .store
        .read(|db| view::read(db, &json!({"kind":"flow","task_id":repair})))?;
    assert_eq!(archived["mode"], "fix");
    assert_eq!(archived["merge"], "released");
    assert!(archived["pushed_at"].is_i64());
    let items = archived["items"].as_array().unwrap();
    for section in ["do", "check", "deliver", "clean"] {
        assert!(items.iter().any(|i| i["section"] == section));
    }
    assert!(
        items
            .iter()
            .all(|i| i["completed_at"].is_i64() && i["kind"] != "reply")
    );
    let tree = environment::candidate(&lab.store.root, &task);
    assert_eq!(environment::git(&tree, &["rev-parse", "HEAD^"])?, latest);
    assert_eq!(environment::git(&tree, &["rev-parse", "main"])?, latest);
    assert_eq!(
        environment::git(&tree, &["rev-parse", "HEAD"])?,
        list["candidate"]
    );
    assert!(
        environment::git(&tree, &["log", "-1", "--format=%B"])?
            .contains(field(&manifest, "commit"))
    );
    assert!(!tree.join("e0d/tests/regression.rs").exists());
    assert_eq!(
        fs::read_to_string(tree.join("e0d/src/follow.rs"))?,
        "pub const VALUE:u8=1;\n"
    );
    lab.store.write(|db| report_regression(db, "follow"))?;
    assert!(!lab.observe(&mut remote)?);
    assert_eq!(
        lab.count("SELECT count(*) FROM events WHERE kind='improvement.rollback'")?,
        1
    );
    let reverted = lab.merge_rollback(&mut remote, &task, &manifest)?;
    let dir = remote.remote.as_ref().unwrap();
    assert_eq!(
        environment::git(dir, &["show", "main:人工改动"])?,
        "前台候选"
    );
    assert_eq!(
        environment::git(dir, &["show", "main:后续改动"])?,
        "后来的提交"
    );
    assert_eq!(
        environment::git(dir, &["show", "main:e0d/src/follow.rs"])?,
        "pub const VALUE:u8=1;"
    );
    assert_eq!(
        lab.count("SELECT count(*) FROM proposals WHERE kind='kernel'")?,
        0
    );
    lab.confirm_release(&reverted)?;
    assert_eq!(lab.list(&task)?["state"], "done");
    assert_eq!(
        lab.count("SELECT count(*) FROM problems WHERE state='open'")?,
        1
    );
    assert_eq!(lab.count("SELECT count(*) FROM work_observations")?, 0);
    assert_eq!(
        lab.count("SELECT count(*) FROM events WHERE kind='improvement.reverted'")?,
        1
    );
    assert_eq!(lab.count("SELECT count(*) FROM messages m JOIN tasks t ON t.id=m.task_id WHERE t.origin='improvement'")?,0);
    Ok(())
}

fn observed_task(db: &Connection, origin: &str, state: queue::TaskState) -> Result<()> {
    let task = ingress::new_task(db, "", origin, "", "替身观察样本")?;
    event(db, "task.claimed", &task, "host", json!({}))?;
    queue::finish_task(db, &task, state, "样本结束", "host", json!({}))
}

#[test]
fn improvement_success_rate_drop_requires_three_tasks_and_a_new_kernel_signature() -> Result<()> {
    let (lab, mut remote, manifest) = merged_repair("kernel/follow.rs", true)?;
    lab.store.write(|db| {
        // 只在替身库模拟第一次签署。换版前的复发计入基线，不能触发回退。
        report_regression(db, "follow")?;
        observed_task(db, "human", queue::TaskState::Done)?;
        observed_task(db, "human", queue::TaskState::Failed)?;
        db.execute(
            "UPDATE proposals SET state='approved' WHERE state='pending'",
            [],
        )?;
        db.execute(
            "UPDATE work_releases SET stage='ready' WHERE stage='awaiting'",
            [],
        )?;
        Ok(())
    })?;
    assert!(!crate::improve::needed(&lab.store)?);
    lab.confirm_release(&manifest)?;
    lab.store.write(|db| {
        observed_task(db, "human", queue::TaskState::Failed)?;
        observed_task(db, "human", queue::TaskState::Failed)?;
        observed_task(db, "autonomous", queue::TaskState::Failed)?;
        observed_task(db, "improvement", queue::TaskState::Failed)?;
        observed_task(db, "human", queue::TaskState::Stopped)
    })?;
    assert!(!lab.observe(&mut remote)?);
    assert!(!crate::improve::needed(&lab.store)?);
    let row = lab
        .store
        .read(|db| one(db, "SELECT baseline,comparison FROM work_observations", []))?;
    let baseline = parsed(field(&row, "baseline"));
    let comparison = parsed(field(&row, "comparison"));
    assert_eq!(baseline["total"], 2);
    assert_eq!(baseline["succeeded"], 1);
    assert_eq!(comparison["total"], 2);
    assert_eq!(comparison["succeeded"], 0);
    assert_eq!(comparison["recurrences"], 0);
    lab.store
        .write(|db| observed_task(db, "human", queue::TaskState::Done))?;
    let task = lab.rollback(&mut remote)?;
    let tree = environment::candidate(&lab.store.root, &task);
    let node = environment::git(&tree, &["rev-parse", "HEAD^^"])?;
    assert_ne!(node, manifest["commit"]);
    assert!(environment::git(&tree, &["log", "-1", "--format=%B"])?.contains(&node));
    let reverted = lab.merge_rollback(&mut remote, &task, &manifest)?;
    let repo = remote.remote.as_ref().unwrap();
    assert_eq!(
        environment::git(repo, &["show", "main:人工改动"])?,
        "前台候选"
    );
    assert_eq!(
        environment::git(repo, &["show", "main:e0d/src/kernel/follow.rs"])?,
        "pub const VALUE:u8=1;"
    );
    let pending = lab.store.read(|db| {
        one(
            db,
            "SELECT p.change FROM work_releases r JOIN proposals p ON p.id=r.proposal
        WHERE p.kind='kernel' AND p.state='pending' AND r.stage='awaiting'",
            [],
        )
    })?;
    let change = parsed(field(&pending, "change"));
    assert_eq!(change["after"], reverted);
    assert!(field(&change, "diff").contains("e0d/src/kernel/follow.rs"));
    assert_eq!(lab.count("SELECT count(*) FROM release_permits")?, 0);
    assert_eq!(lab.list(&task)?["groups"][2]["done"], 0);
    Ok(())
}

#[test]
fn improvement_observation_ignores_missing_baseline_and_expires_on_version_change() -> Result<()> {
    let (lab, mut remote, manifest) = merged_repair("follow.rs", false)?;
    lab.store.write(|db| {
        for _ in 0..3 {
            observed_task(db, "human", queue::TaskState::Failed)?;
        }
        Ok(())
    })?;
    assert!(!lab.observe(&mut remote)?);
    assert_eq!(lab.count("SELECT count(*) FROM work_observations WHERE json_extract(baseline,'$.total')=0 AND json_extract(comparison,'$.total')=3")?,1);
    lab.store.write(|db| {
        let mut next = manifest.clone();
        next["build"] = json!("另一个运行版本");
        event(db, "version.loaded", "", "host", json!({"manifest":next}))?;
        report_regression(db, "follow")
    })?;
    assert!(crate::improve::needed(&lab.store)?);
    assert!(!lab.observe(&mut remote)?);
    assert!(!crate::improve::needed(&lab.store)?);
    assert_eq!(
        lab.count("SELECT count(*) FROM problems WHERE state='superseded'")?,
        1
    );
    assert_eq!(lab.count("SELECT count(*) FROM work_observations")?, 0);
    assert_eq!(
        lab.count("SELECT count(*) FROM events WHERE kind='improvement.regressed'")?,
        0
    );
    Ok(())
}

#[test]
fn improvement_rollback_conflict_does_not_overwrite_later_work() -> Result<()> {
    let (lab, mut remote, _) = merged_repair("follow.rs", false)?;
    let latest = lab.advance_main(&mut remote, "e0d/src/follow.rs", "pub const VALUE:u8=3;\n")?;
    lab.store.write(|db| report_regression(db, "follow"))?;
    assert!(lab.observe(&mut remote)?);
    assert_eq!(lab.count("SELECT count(*) FROM tasks t JOIN work_lists l ON l.task_id=t.id JOIN problems p ON p.id=t.source
        WHERE t.title='回退：跟进功能回归' AND t.state='failed' AND p.state='open'
        AND t.progress LIKE '无法生成撤销提交%' AND l.candidate=''")?,1);
    assert_eq!(lab.count("SELECT count(*) FROM work_observations")?, 0);
    assert!(!lab.merge(&mut remote)?);
    assert_eq!(remote.published.len(), 1);
    assert_eq!(
        environment::git(remote.remote.as_ref().unwrap(), &["rev-parse", "main"])?,
        latest
    );
    Ok(())
}

#[test]
fn improvement_rejected_rollback_never_goes_to_a_writer_or_the_queue() -> Result<()> {
    let (lab, mut remote, _) = merged_repair("follow.rs", false)?;
    lab.store.write(|db| report_regression(db, "follow"))?;
    let task = lab.rollback(&mut remote)?;
    let verifier = lab.claim(field(&task, "id"), "verify")?;
    // 缺少同版复测凭证，不得把宿主的撤销提交退给工程师改写。
    assert!(lab.finish(&verifier, "证据不足")?.is_none());
    assert_eq!(lab.list(&task)?["state"], "failed");
    assert_eq!(lab.count("SELECT count(*) FROM jobs j JOIN work_lists l ON l.task_id=j.task_id
        JOIN tasks t ON t.id=l.task_id WHERE t.origin='improvement' AND l.mode='code' AND j.kind<>'verify'")?,0);
    assert!(cleanup(&lab.store, &[])?);
    assert!(!lab.merge(&mut remote)?);
    assert_eq!(
        lab.count("SELECT count(*) FROM problems WHERE state='open'")?,
        1
    );
    assert_eq!(remote.published.len(), 1);
    Ok(())
}

#[test]
fn improvement_stopped_after_confirmation_retires_the_observation() -> Result<()> {
    let lab = Lab::new()?;
    lab.open_problem()?;
    let writer = lab.start_repair()?;
    let task = field(&writer, "id");
    lab.store.write(|db| {
        // 模拟已确认、尚未回收工作树的清单。停止会撤掉它的合并记录。
        db.execute("INSERT INTO work_merges(list_id,rev,space,project,candidate,tree_hash,queued_at,stage)
            SELECT task_id,1,space,project,'候选','摘要',0,'released' FROM work_lists WHERE task_id=?", [task])?;
        let receipt=event(db,"version.loaded","","host",json!({}))?;
        crate::improve::adopted(db,&json!({"list_id":task,"mode":"fix","source":writer["source"]}),
            &json!({"build":"已加载","commit":"替身提交"}),&receipt)?;
        control::stop(db,task,"手动停止")?;
        report_regression(db,"follow")
    })?;
    assert_eq!(lab.count("SELECT count(*) FROM work_observations")?, 0);
    assert_eq!(
        lab.count("SELECT count(*) FROM problems WHERE state='superseded'")?,
        1
    );
    assert!(!crate::improve::needed(&lab.store)?);
    Ok(())
}

#[test]
fn merge_queue_bisects_one_bad_candidate_and_publishes_the_other_two_once() -> Result<()> {
    let lab = Lab::new()?;
    let first = lab.queue_change("甲", "甲\n")?;
    let bad = lab.queue_change("坏改动", "坏改动\n")?;
    let last = lab.queue_change("乙", "乙\n")?;
    assert_eq!(
        lab.count("SELECT count(*) FROM messages WHERE kind='answer'")?,
        0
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
    assert_eq!(
        lab.count("SELECT count(*) FROM messages WHERE text='全量测试通过，已合并'")?,
        2
    );
    assert_eq!(state["groups"][2]["items"][0]["proof"], "");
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
    assert_eq!(lab.list(&item)?["ledger"]["checks_run"], 2);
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
        lab.count("SELECT count(*) FROM messages WHERE text='全量测试通过，已合并'")?,
        1
    );
    let ledger = &lab.list(&item)?["ledger"];
    assert_eq!(ledger["checks_run"], 2);
    assert_eq!(ledger["checks_reused"], 1);
    assert_eq!(ledger["packages"], 0);
    assert_eq!(ledger["review_rounds"], 1);
    assert!(ledger["first_reply_ms"].is_i64() && ledger["completed_ms"].is_null());
    assert!(cleanup(&lab.store, &[])?);
    let done = &lab.list(&item)?["ledger"];
    let times = lab.store.read(|db| {
        one(
            db,
            "SELECT
        (SELECT min(at) FROM messages WHERE kind='answer')-min(at) reply,
        (SELECT max(completed_at) FROM work_items)-min(at) completed,
        (SELECT sum(ended_at-created_at) FROM attempts) members,
        (SELECT sum(a.created_at-j.created_at) FROM attempts a JOIN jobs j ON j.id=a.job_id) queued
        FROM messages WHERE role='human'",
            [],
        )
    })?;
    assert_eq!(done["first_reply_ms"], times["reply"]);
    assert_eq!(done["completed_ms"], times["completed"]);
    assert_eq!(done["member_ms"], times["members"]);
    assert_eq!(done["queue_ms"], times["queued"]);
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
    // 总对话发起的两项 e0 工作都要回到总对话，且回的是各自的原话。
    assert_eq!(lab.count("SELECT count(*) FROM messages m JOIN work_lists l ON l.task_id=m.task_id AND l.source=m.reply_to
        WHERE m.kind='answer' AND m.goal_id='' AND m.text='全量测试通过，已合并'")?,2);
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
        event(
            db,
            "merge.packaged",
            "",
            "host",
            json!({"lists":[a["id"],b["id"]],"commit":commit}),
        )?;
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
        assert_eq!(lab.list(&co)?["ledger"]["packages"], 1);
        assert_eq!(lab.list(&co)?["ledger"]["checks_run"], 2);
    }
    assert!(cleanup(&lab.store, &[])?);
    let week = crate::observer::query(&lab.store, &json!({"kind":"work_week"}))?;
    assert_eq!(week["totals"]["packages"], 1);
    assert_eq!(week["totals"]["checks_run"], 3);
    assert_eq!(week["totals"]["review_rounds"], 2);
    assert_eq!(week["totals"]["completed"], 2);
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
        lab.count("SELECT count(*) FROM events WHERE kind='problem.blocked'")?,
        1
    );
    assert_eq!(
        lab.count("SELECT count(*) FROM events WHERE kind='problem.opened'")?,
        0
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
    assert_eq!(actual["baseline"]["base"], head);
    assert_eq!(actual["baseline"]["matched"], true);
    assert_ne!(actual["baseline"]["exit_code"], 0);
    assert_eq!(run("fixed")?["reused"], true);
    lab.finish(&writer, "已修复版本号")?;
    lab.verify(&lab.claim(field(&co, "id"), "work_result")?)?;
    assert_eq!(lab.list(&co)?["merge"]["stage"], "queued");
    assert!(lab.merge(&mut Offline::default())?);
    assert!(cleanup(&lab.store, &[])?);
    let done = lab.list(&co)?;
    assert_eq!(done["state"], "done");
    assert_eq!(done["ledger"]["checks_run"], 4);
    assert_eq!(done["ledger"]["checks_reused"], 1);

    let other = lab.send("核对未改动的用例")?;
    let start = lab.call(
        &other,
        "e0_work_start",
        json!({"project":lab.repo,"items":["验证"],"fix":true}),
    )?;
    let writer = lab.dispatch(&other, &start["items"][0])?;
    let tests = Path::new(field(&start, "worktree")).join("e0d/tests");
    fs::create_dir_all(&tests)?;
    fs::write(tests.join("regression.rs"), "#[test] fn unchanged(){}\n")?;
    let never_failed = lab.call(
        &writer,
        "e0_check",
        json!({"kind":"reproduce","target":"regression","case":"unchanged"}),
    )?;
    assert_eq!(never_failed["passed"], false, "{never_failed}");
    assert_eq!(never_failed["baseline"]["passed"], true);
    assert_eq!(lab.store.read(|db|one(db,"SELECT count(*) n FROM work_items WHERE list_id=? AND kind IN ('checks','reproduce') AND completed_at IS NOT NULL",[field(&other,"id")]))?["n"],0);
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

#[test]
fn uncovered_file_defers_the_answer_until_the_accepted_suite() -> Result<()> {
    let lab = Lab::new()?;
    let co = lab.send("更新未识别格式")?;
    let task = field(&co, "id");
    let start = lab.call(
        &co,
        "e0_work_start",
        json!({"project":lab.repo,"items":["更新数据"]}),
    )?;
    let worker = lab.dispatch(&co, &start["items"][0])?;
    fs::write(
        Path::new(field(&start, "worktree")).join("记录.xyz"),
        "记录.xyz\n",
    )?;
    lab.finish(&worker, "交回")?;
    let pending = "SELECT count(*) FROM work_items WHERE kind='full' AND title='全量测试' AND completed_at IS NULL";
    assert_eq!(lab.count(pending)?, 1);
    let owner = lab.claim(task, "work_result")?;
    lab.verify(&owner)?;
    let answers = "SELECT count(*) FROM messages WHERE kind='answer'";
    assert_eq!(lab.count(answers)?, 0);
    assert_eq!(lab.list(&co)?["merge"]["stage"], "queued");
    assert!(!cleanup(&lab.store, &[])?);
    let mut remote = Offline {
        lost_ack: true,
        ..Default::default()
    };
    assert!(lab.merge(&mut remote).is_err());
    assert_eq!(lab.count(answers)?, 0);
    assert!(lab.merge(&mut remote)?);
    assert_eq!(lab.count(pending)?, 0);
    assert_eq!(lab.count(answers)?, 1);
    assert_eq!(remote.suites.len(), 1);
    let merged = lab.list(&co)?;
    let message = lab.store.read(|db| {
        one(
            db,
            "SELECT id,reply_to FROM messages WHERE kind='answer' AND task_id=?",
            [task],
        )
    })?;
    assert_eq!(message["reply_to"], merged["source"]);
    assert_eq!(merged["groups"][2]["items"][0]["proof"], message["id"]);
    assert_eq!(lab.count("SELECT count(*) FROM work_items i JOIN work_merges m ON m.list_id=i.list_id AND m.suite=i.proof WHERE i.kind='full'")?,1);
    assert!(cleanup(&lab.store, &[])?);
    assert_eq!(lab.list(&co)?["state"], "done");
    Ok(())
}

#[test]
fn renderer_rules_use_the_final_diff_and_expire_when_the_candidate_changes() -> Result<()> {
    let lab = Lab::new()?;
    let co = lab.send("调整聊天样式")?;
    let task = field(&co, "id");
    let start = lab.call(
        &co,
        "e0_work_start",
        json!({"project":lab.repo,"items":["改聊天","改模型"]}),
    )?;
    let root = Path::new(field(&start, "worktree")).join("desktop/src/renderer");
    fs::create_dir_all(&root)?;
    let writer = lab.dispatch(&co, &start["items"][0])?;
    fs::write(root.join("chat.tsx"), "第一版\n")?;
    fs::write(root.join("chat.css"), "第一版\n")?;
    lab.finish(&writer, "提交聊天")?;
    let list = lab.list(&co)?;
    let specs = || {
        lab.store.read(|db|query(db,"SELECT json_extract(resource,'$.kind') kind,json_extract(resource,'$.case') test,reason,proof FROM work_items WHERE kind='host' ORDER BY kind",[]))
    };
    let first = specs()?;
    assert_eq!(first.len(), 2, "{list}");
    assert_eq!(first[0]["kind"], "desktop");
    assert_eq!(first[1]["kind"], "types");
    assert!(first.iter().all(|v| v["reason"] == "改了界面代码"));
    assert_eq!(
        lab.count("SELECT count(*) FROM work_items WHERE kind='full'")?,
        0
    );
    let resume = lab.claim(task, "work_result")?;
    let second = lab.dispatch(&resume, &start["items"][1])?;
    fs::remove_file(root.join("chat.tsx"))?;
    fs::remove_file(root.join("chat.css"))?;
    fs::write(root.join("model.tsx"), "第二版\n")?;
    lab.finish(&second, "改为模型页")?;
    let latest = specs()?;
    assert_eq!(latest.len(), 2);
    assert_ne!(latest[0]["test"], first[0]["test"]);
    assert!(latest.iter().all(|v| v["proof"] == ""));
    assert_eq!(
        lab.list(&co)?["files"],
        json!(["desktop/src/renderer/model.tsx"])
    );
    Ok(())
}

#[test]
#[cfg_attr(e0_replay_tests, ignore = "需要在外层独立验证命令沙箱")]
fn automatic_ui_checks_wait_for_environment_and_bind_each_tree() -> Result<()> {
    let lab = Lab::new()?;
    let desktop = lab.repo.join("desktop");
    for folder in ["src/renderer", "scripts", "tests"] {
        fs::create_dir_all(desktop.join(folder))?;
    }
    fs::write(desktop.join("package.json"), "{}")?;
    fs::write(desktop.join("package-lock.json"), "{}")?;
    fs::write(
        desktop.join("scripts/build.mjs"),
        "import {copyFileSync} from 'node:fs';copyFileSync('src/renderer/chat.tsx','built')",
    )?;
    fs::write(desktop.join("tests/renderer.test.ts"), "候选测试")?;
    fs::write(desktop.join("src/renderer/chat.tsx"), "原版\n")?;
    let commit = environment::commit(&lab.repo, "模拟界面工程")?;
    environment::git(&lab.repo, &["update-ref", "refs/heads/main", &commit])?;
    let co = lab.send("界面检查")?;
    let task = field(&co, "id");
    let start = lab.call(
        &co,
        "e0_work_start",
        json!({"project":lab.repo,"items":["聊天"]}),
    )?;
    let writer = lab.dispatch(&co, &start["items"][0])?;
    let file = Path::new(field(&start, "worktree")).join("desktop/src/renderer/chat.tsx");
    fs::write(&file, "第一版\n")?;
    lab.finish(&writer, "交回第一版")?;
    assert!(lab.claim(task, "work_result").is_err());
    let stop = AtomicBool::new(false);
    let advance = || check::advance(&lab.store, &stop);
    assert!(advance()?);
    assert_eq!(lab.list(&co)?["blocked"]["code"], "dependencies");
    assert!(!advance()?);
    let ran = || lab.count("SELECT count(*) FROM events WHERE kind='work.checked'");
    assert_eq!(ran()?, 0);
    let deps = desktop.join("node_modules");
    fs::create_dir_all(deps.join("typescript/bin"))?;
    fs::create_dir_all(deps.join("tsx/dist"))?;
    fs::write(
        deps.join("typescript/bin/tsc"),
        "require('node:assert/strict').deepEqual(process.argv.slice(2),['--noEmit'])",
    )?;
    fs::write(
        deps.join("tsx/dist/cli.mjs"),
        r#"
import assert from 'node:assert/strict'
import {readFileSync} from 'node:fs'
const name='消息重试沿用请求号，引用原任务、流式显示与定向停止'
assert.deepEqual(process.argv.slice(2),['--test','--test-reporter=tap','--test-name-pattern=^'+name+'$','tests/renderer.test.ts'])
const failed=readFileSync('built','utf8').trim()==='第一版'
console.log((failed?'not ok':'ok')+' 1 - '+name)
if(failed)process.exitCode=1
"#,
    )?;
    lab.store.write(|db| {
        db.execute("UPDATE work_blocks SET retry_at=0", [])?;
        Ok(())
    })?;
    assert!(preflight::resume(&lab.store, &stop)?);
    for n in 1..=2 {
        assert!(advance()?);
        assert!(advance()?);
        assert!(!advance()?);
        assert_eq!(ran()?, n * 2);
        let owner = lab.claim(task, "work_result")?;
        let lookup = lab.call(&owner, "e0_check", json!({"kind":"types"}))?;
        assert_eq!(lookup["passed"], true);
        assert_eq!(lookup["reused"], true);
        assert_eq!(ran()?, n * 2);
        if n == 1 {
            lab.call(&owner, "e0_verify_request", json!({"text":"核对第一版"}))?;
            lab.finish(&owner, "待验")?;
            lab.submit_verification(task)?;
            assert!(lab.list(&co)?["merge"].is_null());
            let again = lab.claim(task, "feedback")?;
            let next = lab.dispatch(&again, &start["items"][0])?;
            fs::write(&file, "第二版\n")?;
            lab.finish(&next, "修正")?;
            assert_eq!(
                lab.count("SELECT count(*) FROM work_items WHERE kind='host' AND proof<>''")?,
                0
            );
        } else {
            lab.call(&owner, "e0_verify_request", json!({"text":"核对最终提交"}))?;
            lab.finish(&owner, "再验")?;
            lab.submit_verification(task)?;
            assert_eq!(
                lab.count("SELECT count(*) FROM jobs WHERE kind='feedback'")?,
                1
            );
        }
    }
    let list = lab.list(&co)?;
    assert_eq!(list["merge"]["stage"], "queued", "{list}");
    assert_eq!(list["groups"][1]["done"], list["groups"][1]["total"]);
    assert_eq!(list["ledger"]["review_rounds"], 2);
    assert_eq!(list["ledger"]["checks_run"], 6);
    assert_eq!(list["ledger"]["checks_reused"], 2);
    assert_eq!(
        lab.count("SELECT count(*) FROM messages WHERE text='已修好，排队合并'")?,
        1
    );
    Ok(())
}

#[test]
fn an_old_receipt_cannot_pass_a_new_candidate_even_after_a_positive_review() -> Result<()> {
    let lab = Lab::new()?;
    let co = lab.send("修复两个版本")?;
    let task = field(&co, "id");
    let start = lab.call(
        &co,
        "e0_work_start",
        json!({"project":lab.repo,"fix":true,"items":["第一项","第二项"]}),
    )?;
    let path = Path::new(field(&start, "worktree")).join("界面.txt");
    let first = lab.dispatch(&co, &start["items"][0])?;
    fs::write(&path, "旧版本\n")?;
    lab.finish(&first, "交回第一项")?;
    let owner = lab.claim(task, "work_result")?;
    let second = lab.dispatch(&owner, &start["items"][1])?;
    fs::write(&path, "新版本\n")?;
    lab.finish(&second, "交回第二项")?;
    lab.store.write(|db|{
        // 模拟一份晚到的旧树通过回执。即使投影误勾，也不能用它为新版背书。
        let old = one(db,"SELECT json_extract(data,'$.tree_hash') hash FROM events WHERE kind='work.candidate' ORDER BY seq LIMIT 1",[])?;
        let scope=check::source(db,task)?;
        let receipt=event(db,"work.checked",task,"host",json!({"tree_hash":old["hash"],"passed":true}))?;
        let spec=json!({"kind":"reproduce","target":"example","case":"old"});
        db.execute("INSERT INTO work_checks VALUES(?,?,?,?,'','',?)",params![field(&scope,"scope"),field(&old,"hash"),spec.to_string(),receipt,json!({"reproduced":true,"passed":true}).to_string()])?;
        complete(db,task,"reproduce",&receipt)?;
        Ok(())
    })?;
    let result = lab.claim(task, "work_result")?;
    lab.call(&result, "e0_verify_request", json!({"text":"申请验证"}))?;
    lab.finish(&result, "已验证")?;
    lab.submit_verification(task)?;
    assert!(lab.list(&co)?["merge"].is_null());
    assert_eq!(
        lab.count("SELECT count(*) FROM jobs WHERE kind='feedback'")?,
        1
    );
    assert_eq!(
        lab.count("SELECT count(*) FROM messages WHERE kind='answer'")?,
        0
    );
    Ok(())
}

#[test]
#[cfg_attr(e0_replay_tests, ignore = "需要在外层独立验证命令沙箱")]
fn one_named_failure_needs_a_matching_host_replay_and_yields_to_foreground() -> Result<()> {
    let lab = Lab::new()?;
    let dir = lab.repo.join("e0d");
    fs::create_dir_all(dir.join("src"))?;
    fs::create_dir_all(dir.join("tests"))?;
    fs::create_dir_all(lab.repo.join("desktop"))?;
    fs::write(lab.repo.join("desktop/说明.md"), "替身")?;
    fs::write(
        dir.join("Cargo.toml"),
        "[package]\nname='signal'\nversion='0.1.0'\nedition='2024'\n",
    )?;
    fs::write(
        dir.join("Cargo.lock"),
        "version = 4\n[[package]]\nname='signal'\nversion='0.1.0'\n",
    )?;
    fs::write(dir.join("src/lib.rs"), "pub const OK: bool = true;\n")?;
    fs::write(
        dir.join("tests/probe.rs"),
        r#"
#[test] fn stable(){panic!("模拟同一错误")}
#[test] fn transient(){assert!(signal::OK)}
#[test] fn different(){if signal::OK {panic!("主线的另一种失败")} else {panic!("候选才出现的失败")}}
"#,
    )?;
    let main = environment::commit(&lab.repo, "最小复现项目")?;
    environment::git(&lab.repo, &["update-ref", "refs/heads/main", &main])?;
    lab.store.write(|db| {
        db.execute(
            "UPDATE approval_policy SET body=? WHERE kind='source'",
            [json!({"directory":lab.repo}).to_string()],
        )?;
        Ok(())
    })?;
    let co = lab.send("核对一次失败")?;
    let start = lab.call(
        &co,
        "e0_work_start",
        json!({"project":"e0-self","items":["核对"]}),
    )?;
    let work = Path::new(field(&start, "worktree"));
    fs::write(work.join("e0d/src/lib.rs"), "pub const OK: bool = false;\n")?;
    for case in ["transient", "different", "stable"] {
        let result = lab.call(
            &co,
            "e0_check",
            json!({"kind":"rust","target":"probe","case":case}),
        )?;
        assert_eq!(result["matched"], true, "{result}");
        assert_eq!(result["passed"], false, "{result}");
        let signal=lab.call(&co,"e0_problem_report",json!({"receipt":result["receipt"],"metric":1,"code":"receipt_failed","reproduce":"command"}))?;
        assert!(signal["id"].is_string());
    }
    let stop = std::sync::atomic::AtomicBool::new(false);
    assert_eq!(
        lab.count("SELECT count(*) FROM problems WHERE state='collecting'")?,
        3
    );
    assert!(!crate::improve::needed(&lab.store)?);
    assert!(!crate::improve::advance(&lab.store, &stop)?);
    assert_eq!(
        lab.count("SELECT count(*) FROM events WHERE kind='problem.replayed'")?,
        0
    );
    // 即便信号先到，随后手动停止也不能触发复跑。
    lab.store.write(|db| {
        db.execute(
            "UPDATE tasks SET state='stopped' WHERE id=?",
            [field(&co, "id")],
        )?;
        Ok(())
    })?;
    assert!(!crate::improve::needed(&lab.store)?);
    // 前台已经按失败结束，后台只能读授权主线，不能把成员副本当成复现依据。
    lab.store.write(|db| {
        db.execute(
            "UPDATE tasks SET state='failed' WHERE id=?",
            [field(&co, "id")],
        )?;
        Ok(())
    })?;
    assert!(crate::improve::needed(&lab.store)?);
    let held = crate::kernel::merge::locked(&lab.store)?.unwrap();
    assert!(!crate::improve::advance(&lab.store, &stop)?);
    drop(held);
    for expected in [0, 0, 1] {
        assert!(crate::improve::advance(&lab.store, &stop)?);
        assert_eq!(
            lab.count("SELECT count(*) FROM problems WHERE state='open'")?,
            expected
        );
    }
    assert_eq!(
        lab.count("SELECT count(*) FROM events WHERE kind='problem.replayed'")?,
        3
    );
    assert_eq!(lab.count("SELECT count(*) FROM events WHERE kind='problem.opened' AND json_extract(data,'$.reproduced')=1")?,1);
    assert_eq!(lab.count("SELECT count(*) FROM events WHERE kind LIKE 'problem.%' AND (data LIKE '%模拟同一错误%' OR data LIKE '%probe%')")?,0);
    Ok(())
}

#[test]
fn ledger_follows_all_children_attempts_and_the_first_formal_answer() -> Result<()> {
    let lab = Lab::new()?;
    let co = lab.send("核对这件事的用时")?;
    let task = field(&co, "id");
    let pending = lab.list(&co)?;
    assert!(pending["ledger"]["first_reply_ms"].is_null());
    assert!(pending["ledger"]["completed_ms"].is_null());
    let nested=lab.store.write(|db|{
        let sub=child(db,task,"core","en-1","子任务")?;
        let nested=child(db,&sub,"core","en-1","子任务的子任务")?;
        let at=now()-10_000;
        db.execute("UPDATE messages SET at=? WHERE role='human' AND task_id=?",params![at,task])?;
        db.execute("UPDATE jobs SET created_at=?",[at])?;
        db.execute("UPDATE attempts SET created_at=?,ended_at=?,state='delivered'",params![at+100,at+1100])?;
        for (id,child,begin,end,prior) in [("第一轮",&sub,200,700,""),("重排",&sub,1200,2000,"第一轮"),("验证",&nested,300,1800,"")]{
            db.execute("INSERT INTO attempts(id,job_id,task_id,member_id,rev,created_at,ended_at,state,provider,model,effort,build,prior)
                SELECT ?,id,task_id,member_id,rev,?,?,'delivered','codex','','','',? FROM jobs WHERE task_id=?",
                params![id,at+begin,at+end,prior,child])?;
        }
        db.execute("UPDATE jobs SET state='done'",[])?;
        event(db,"turn.unknown",&sub,"en-1",json!({"attempt_id":"第一轮","reason":"效果待核对"}))?;
        event(db,"task.unknown",&sub,"host",json!({}))?;
        event(db,"work.reviewed",task,"host",json!({"receipts":["甲","乙","丙"],"passed":false}))?;
        event(db,"work.reviewed",task,"host",json!({"receipts":["丁"],"passed":true}))?;
        event(db,"work.checked",&nested,"host",json!({"passed":true}))?;
        event(db,"receipt",&nested,"en-1",json!({"host_tool":"e0_check","item":{"reused":true}}))?;
        message(db,task,"","reminder","不是正式回复",json!({}))?;
        let first=message(db,task,"co-1","answer","第一次答复",json!({}))?;
        db.execute("UPDATE messages SET at=? WHERE id=?",params![at+3000,first])?;
        message(db,task,"co-1","answer","后续进度",json!({}))?;
        db.execute("UPDATE work_items SET completed_at=? WHERE list_id=?",params![at+5000,task])?;
        db.execute("UPDATE tasks SET state='done'",[])?;
        Ok(nested)
    })?;
    let unrelated = lab.send("另一个问题")?;
    let list = lab.list(&co)?;
    let ledger = &list["ledger"];
    assert_eq!(ledger["first_reply_ms"], 3000, "{ledger}");
    assert_eq!(ledger["completed_ms"], 5000);
    assert_eq!(ledger["member_ms"], 3800);
    assert_eq!(ledger["queue_ms"], 1100);
    assert_eq!(ledger["checks_run"], 1);
    assert_eq!(ledger["checks_reused"], 1);
    assert_eq!(ledger["packages"], 0);
    assert_eq!(ledger["unknown"], 1);
    assert_eq!(ledger["review_rounds"], 2);
    assert_eq!(&lab.list(&json!({"id":nested}))?["ledger"], ledger);
    assert!(lab.list(&unrelated)?["ledger"]["completed_ms"].is_null());
    Ok(())
}

#[test]
fn weekly_report_compares_other_completed_work_in_the_same_class_only() -> Result<()> {
    let lab = Lab::new()?;
    for (title, mode, elapsed) in [
        ("正常问答", "question", 100),
        ("长问答", "question", 201),
        ("只有一件修复", "fix", 1000),
        ("同类甲", "code", 50),
        ("恰好两倍", "code", 100),
        ("上周的问答", "question", 8000),
    ] {
        let co = lab.send(title)?;
        let task = field(&co, "id");
        lab.finish(&co, "已经答复")?;
        lab.store.write(|db| {
            db.execute(
                "UPDATE work_lists SET mode=? WHERE task_id=?",
                params![mode, task],
            )?;
            db.execute(
                "UPDATE attempts SET ended_at=created_at+? WHERE task_id=?",
                params![elapsed, task],
            )?;
            if title == "上周的问答" {
                db.execute(
                    "UPDATE messages SET at=at-8*86400000 WHERE task_id=?",
                    [task],
                )?;
            }
            Ok(())
        })?;
    }
    let pending = lab.send("刚收到的问题")?;
    lab.store.write(|db| {
        db.execute(
            "UPDATE work_lists SET mode='planning' WHERE task_id=?",
            [field(&pending, "id")],
        )?;
        Ok(())
    })?;
    let report = crate::observer::query(&lab.store, &json!({"kind":"work_week"}))?;
    let rows = report["items"].as_array().context("缺少逐件账目")?;
    assert_eq!(rows.len(), 6);
    let long: Vec<_> = rows
        .iter()
        .filter(|row| row["over_twice"] == true)
        .collect();
    assert_eq!(long.len(), 1, "{rows:?}");
    assert_eq!(long[0]["title"], "长问答");
    assert_eq!(long[0]["peer_ms"], 100);
    assert!(
        rows.iter()
            .any(|r| r["task_id"] == pending["id"] && r["first_reply_ms"].is_null())
    );
    assert_eq!(report["totals"]["completed"], 5);
    assert_eq!(report["totals"]["answered"], 5);
    Ok(())
}

#[test]
fn display_name_is_bound_on_dispatch_without_editing_snapshots_or_messages() -> Result<()> {
    let lab = Lab::new()?;
    let set = |name: &str, initial: bool| {
        lab.store.write(|db| {
            control::apply(
                db,
                &lab.store.root,
                &json!({"action":"profile","id":"human","name":name,"initial":initial}),
            )
        })
    };
    for name in ["  ", "换\n行", "名字长度不能超过十二个字符限制"] {
        assert!(set(name, false).is_err());
    }
    assert_eq!(set("  清禾  ", true)?["name"], "清禾");
    let msg = "材料原文中的 人类、本人、你、{{称呼}} 都不要改";
    let co = lab.send(msg)?;
    let snapshot = || {
        lab.store
            .read(|db| query(db, "SELECT rev,text FROM config_revisions ORDER BY rev", []))
    };
    let before = snapshot()?;
    let context = |name: &str| -> Result<()> {
        let prompt = lab
            .store
            .read(|db| ensemble::context(db, field(&co, "job_id")))?;
        assert!(prompt.contains(&format!("直接与{name}协作")), "{prompt}");
        assert!(prompt.contains(&format!("说明送达{name}后")));
        assert!(prompt.contains("本人的检查者"));
        assert!(!prompt.contains("{{称呼}}"));
        let tools = lab.store.read(|db| ensemble::tools(db, "co-1"))?;
        assert!(
            json!(tools)
                .to_string()
                .contains(&format!("{name}提出长期工作"))
        );
        let state = lab
            .store
            .read(|db| view::read(db, &json!({"scope":"workspace"})))?;
        assert_eq!(state["human_name"], name);
        assert_eq!(state["messages"][0]["text"], msg);
        let phone = lab.store.read(|db| view::phone(db, &json!({})))?;
        assert_eq!(phone["human_name"], name);
        assert_eq!(
            lab.list(&co)?["groups"][2]["items"][0]["title"],
            format!("回复 {name}")
        );
        Ok(())
    };
    context("清禾")?;
    set("星遥", false)?;
    assert_eq!(set("旧窗口", true)?["name"], "星遥");
    context("星遥")?;
    assert_eq!(before, snapshot()?);
    Ok(())
}

impl Lab {
    fn edit(&self, task: &str, mut input: Value) -> Result<Value> {
        self.store.write(|db| {
            input["id"] = task.into();
            input["rev"] = one(db, "SELECT rev FROM tasks WHERE id=?", [task])?["rev"].clone();
            control::apply(db, &self.store.root, &input)
        })
    }
}

#[test]
fn extra_checks_require_output_from_this_verification_and_gate_a_queued_candidate() -> Result<()> {
    let lab = Lab::new()?;
    let co = lab.send("核对窄窗口")?;
    let task = field(&co, "id");
    let start = lab.call(
        &co,
        "e0_work_start",
        json!({"project":lab.repo,"items":["改窗口"]}),
    )?;
    let writer = lab.dispatch(&co, &start["items"][0])?;
    fs::write(
        Path::new(field(&start, "worktree")).join("界面.txt"),
        "窄窗口",
    )?;
    lab.finish(&writer, "交回")?;
    let owner = lab.claim(task, "work_result")?;
    lab.verify(&owner)?;
    assert_eq!(lab.count("SELECT count(*) FROM work_merges")?, 1);
    let candidate = lab.list(&co)?["candidate"].clone();
    let input = json!({"action":"check_add","title":"窄窗口下也截一张"});
    let dropped = lab.edit(task, input.clone())?;
    assert_eq!(lab.count("SELECT count(*) FROM work_merges")?, 0);
    lab.edit(
        task,
        json!({"action":"check_remove","item_id":dropped["id"]}),
    )?;
    assert_eq!(
        lab.count("SELECT count(*) FROM jobs WHERE kind='feedback' AND state='queued'")?,
        0
    );
    assert_eq!(lab.list(&co)?["merge"]["stage"], "queued");
    assert_eq!(lab.list(&co)?["candidate"], candidate);
    assert_eq!(
        lab.count("SELECT count(*) FROM messages WHERE kind='answer'")?,
        1
    );
    let item = lab.edit(task, input.clone())?;
    assert!(lab.edit(task, input).is_err());
    assert_eq!(lab.count("SELECT count(*) FROM work_merges")?, 0);
    let retry = lab.claim(task, "feedback")?;
    assert!(field(&retry, "context").contains("窄窗口下也截一张"));
    lab.call(
        &retry,
        "e0_verify_request",
        json!({"text":"核对窄窗口截图"}),
    )?;
    lab.finish(&retry, "补验")?;
    let v = lab.claim(task, "verify")?;
    let receipt=lab.store.write(|db| event(db,"receipt",task,"ve-1",json!({
        "attempt_id":v["attempt_id"],"stage":"completed","item":{"type":"commandExecution","exitCode":0,"stdout":"宽 800，无遮挡"}
    })))?;
    let mut report = json!({"method":"窄窗口截图","expected":"无遮挡","observed":"已截图","scope":"界面","gaps":"无","verdict":"supported"});
    assert!(
        lab.call(&v, "e0_verification_submit", report.clone())
            .is_err()
    );
    report["checks"] = json!([{"item_id":item["id"],"observed":"没有出现的文字"}]);
    assert!(
        lab.call(&v, "e0_verification_submit", report.clone())
            .is_err()
    );
    report["checks"][0]["observed"] = "宽 800，无遮挡".into();
    lab.call(&v, "e0_verification_submit", report)?;
    lab.finish(&v, "核对通过")?;
    assert_eq!(lab.count("SELECT count(*) FROM work_merges")?, 1);
    assert_eq!(
        lab.count("SELECT count(*) FROM messages WHERE kind='answer'")?,
        1
    );
    let list = lab.list(&co)?;
    let check = list["groups"][1]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["id"] == item["id"])
        .unwrap();
    assert!(check["completed_at"].is_i64());
    lab.store.write(|db| {
        let hash = one(db, "SELECT tree_hash FROM work_merges", [])?;
        db.execute(
            "UPDATE work_items SET proof=? WHERE kind='custom'",
            [receipt],
        )?;
        assert_eq!(
            check::missing(db, task, field(&hash, "tree_hash"))?.len(),
            1
        );
        db.execute("UPDATE work_merges SET stage='sending'", [])?;
        Ok(())
    })?;
    assert!(
        lab.edit(
            task,
            json!({"action":"check_add","title":"不可插入正在推送的版本"})
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn a_check_added_after_the_report_keeps_the_producer_and_requests_supplemental_verification()
-> Result<()> {
    let lab = Lab::new()?;
    let co = lab.send("核对即将交付的改动")?;
    let task = field(&co, "id");
    let start = lab.call(
        &co,
        "e0_work_start",
        json!({"project":lab.repo,"items":["改界面"]}),
    )?;
    let writer = lab.dispatch(&co, &start["items"][0])?;
    fs::write(
        Path::new(field(&start, "worktree")).join("界面.txt"),
        "第一版",
    )?;
    lab.finish(&writer, "已交回")?;
    let candidate = lab.list(&co)?["candidate"].clone();
    let owner = lab.claim(task, "work_result")?;
    lab.call(&owner, "e0_verify_request", json!({"text":"核对文件"}))?;
    lab.finish(&owner, "已交回")?;
    let verifier = lab.claim(task, "verify")?;
    lab.store.write(|db| event(db,"receipt",task,"ve-1",json!({
        "attempt_id":verifier["attempt_id"],"stage":"completed","item":{"type":"commandExecution","exitCode":0}
    })))?;
    lab.call(&verifier,"e0_verification_submit",json!({
        "method":"独立读取","expected":"第一版","observed":"第一版","scope":"界面","gaps":"无","verdict":"supported"
    }))?;
    lab.edit(task, json!({"action":"check_add","title":"检查深色界面"}))?;
    lab.finish(&verifier, "验证通过")?;
    let list = lab.list(&co)?;
    assert_eq!(list["candidate"], candidate);
    assert_eq!(list["groups"][0]["done"], 1);
    assert!(list["merge"].is_null());
    assert_eq!(
        lab.count("SELECT count(*) FROM messages WHERE kind='answer'")?,
        0
    );
    let retry = lab.claim(task, "feedback")?;
    assert!(field(&retry, "context").contains("检查深色界面"));
    assert!(field(&retry, "prompt").contains("保留本版候选"));
    Ok(())
}

#[test]
fn only_personal_checks_can_be_removed_and_confirmed_rules_follow_the_final_diff() -> Result<()> {
    let lab = Lab::new()?;
    let co = lab.send("分别调整界面与文档")?;
    let task = field(&co, "id");
    let start = lab.call(
        &co,
        "e0_work_start",
        json!({"project":lab.repo,"items":["改登录页"]}),
    )?;
    let input = json!({"action":"check_add","title":"深色与浅色各截一张"});
    let item = lab.edit(task, input.clone())?;
    assert!(
        lab.edit(
            task,
            json!({"action":"check_remove","item_id":lab.list(&co)?["groups"][1]["items"][0]["id"]})
        )
        .is_err()
    );
    lab.edit(task, json!({"action":"check_remove","item_id":item["id"]}))?;
    let item = lab.edit(task, input)?;
    let writer = lab.dispatch(&co, &start["items"][0])?;
    let root = Path::new(field(&start, "worktree")).join("desktop/src/renderer");
    fs::create_dir_all(&root)?;
    fs::write(root.join("profile.tsx"), "新版")?;
    lab.finish(&writer, "交回")?;
    let preview = lab.list(&co)?["rule"].clone();
    assert_eq!(preview["category"], "ui");
    assert!(preview["checks"].to_string().contains("类型检查"));
    let mut confirm = json!({"action":"check_rule","item_id":item["id"]});
    assert!(lab.edit(task, confirm.clone()).is_err());
    assert_eq!(lab.count("SELECT count(*) FROM work_rules")?, 0);
    confirm["preview"] = preview;
    lab.edit(task, confirm)?;
    assert!(
        lab.edit(task, json!({"action":"check_remove","item_id":item["id"]}))
            .is_err()
    );
    // 变成规则时原委托的要求仍保留，后来的委托按最终差异选择。
    lab.store
        .write(|db| rules::generate(db, task, &["说明.md"]))?;
    assert_eq!(
        lab.count("SELECT count(*) FROM work_items WHERE kind='custom' AND owner='rule'")?,
        1
    );
    let next = lab.send("另改聊天页")?;
    let other = field(&next, "id");
    lab.call(
        &next,
        "e0_work_start",
        json!({"project":lab.repo,"items":["改聊天"]}),
    )?;
    let generated =
        || lab.count("SELECT count(*) FROM work_items WHERE kind='custom' AND owner='rule'");
    assert_eq!(generated()?, 1);
    lab.store
        .write(|db| rules::generate(db, other, &["desktop/src/renderer/chat.css"]))?;
    assert_eq!(generated()?, 2);
    lab.store
        .write(|db| rules::generate(db, other, &["说明.md"]))?;
    assert_eq!(generated()?, 1);
    Ok(())
}

#[test]
fn canvas_uses_the_original_message_open_checks_and_todays_completed_work() -> Result<()> {
    let lab = Lab::new()?;
    let canvas = || {
        lab.store
            .read(|db| Ok(view::read(db, &json!({"scope":"workspace"}))?["canvas"].clone()))
    };
    let question = lab.send("什么时候生效？")?;
    let task = field(&question, "id");
    assert_eq!(canvas()?["active"][0]["title"], "什么时候生效？");
    lab.finish(&question, "确认后生效。")?;
    let done = canvas()?;
    assert!(done["active"].as_array().unwrap().is_empty());
    assert_eq!(done["finished"][0]["mode"], "question");
    assert!(done["finished"][0]["first_reply_ms"].is_i64());
    lab.store.write(|db| {
        db.execute(
            "UPDATE messages SET at=at-172800000 WHERE task_id=?",
            [task],
        )?;
        db.execute(
            "UPDATE work_items SET completed_at=completed_at-172800000 WHERE list_id=?",
            [task],
        )?;
        Ok(())
    })?;
    assert_eq!(canvas()?["finished"], json!([]));
    let co = lab.send("核对变更")?;
    let start = lab.call(
        &co,
        "e0_work_start",
        json!({"project":lab.repo,"items":["改右栏"]}),
    )?;
    let writer = lab.dispatch(&co, &start["items"][0])?;
    let data = canvas()?;
    let active = &data["active"][0];
    assert_eq!(active["task_id"], co["id"]);
    assert!(
        active["people"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["id"] == "en-1" && p["since"].is_i64())
    );
    assert_eq!(
        active["items"].as_array().unwrap().len(),
        lab.count("SELECT count(*) FROM work_items WHERE kind<>'reply'")? as usize + 1
    );
    assert!(active["assigned_at"].is_i64());
    assert!(active["member_ms"].is_i64());
    fs::write(
        Path::new(field(&start, "worktree")).join("界面.txt"),
        "已改",
    )?;
    lab.finish(&writer, "已交回")?;
    lab.verify(&lab.claim(field(&co, "id"), "work_result")?)?;
    assert!(canvas()?["batch"].is_null());
    lab.store.write(|db| {
        let id = field(&co, "id");
        event(db, "merge.batch", id, "host", json!({"lists":[id]}))?;
        event(
            db,
            "merge.progress",
            id,
            "host",
            json!({"lists":[id],"phase":"宿主测试","step":2,"total":4}),
        )?;
        Ok(())
    })?;
    let queued = canvas()?;
    assert_eq!(queued["batch"]["lists"], json!([co["id"]]));
    assert_eq!(queued["batch"]["number"], 1);
    assert_eq!(queued["batch"]["phase"], "宿主测试");
    assert_eq!(queued["batch"]["step"], 2);
    assert_eq!(queued["batch"]["total"], 4);
    assert!(
        queued["active"][0]["people"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["id"] == "en-1" && p["state"] == "done")
    );
    assert_eq!(queued["active"][0]["merge"], "queued");
    assert!(queued["active"][0]["first_reply_ms"].is_i64());
    lab.store
        .write(|db| preflight::block(db, field(&co, "id"), "temporary"))?;
    let blocked = canvas()?;
    assert!(blocked["active"][0]["blocked_at"].is_i64());
    assert_eq!(blocked["active"][0]["blocked"], "temporary");
    assert!(!blocked.to_string().contains("commandExecution"));
    Ok(())
}
