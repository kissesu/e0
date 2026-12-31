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
            db.execute(
                "UPDATE approval_policy SET body=? WHERE kind='source'",
                [json!({"directory":repo}).to_string()],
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
        if j["work_item"].is_string() {
            candidate(&self.store, j)?;
        }
        self.store.write(|db| {
            assert!(queue::returned(db, job, attempt, text)?);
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
