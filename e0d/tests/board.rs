//! 仅使用临时用户目录、真实协调队列和本机离线命令。原生回执按适配器协议喂给宿主。
use anyhow::{Context, Result};
use e0d::{
    db::{Store, event, field, id, one, query},
    ensemble, ingress, queue,
};
use rusqlite::params;
use serde_json::{Value, json};
use std::{fs, process::Command};
use tempfile::TempDir;

#[path = "study/board_screens.rs"]
mod desktop;
#[path = "study/scratch.rs"]
mod scratch;

struct Lab {
    _dir: TempDir,
    store: Store,
    core: String,
}

impl Lab {
    fn new() -> Result<Self> {
        let dir = tempfile::tempdir()?;
        let store = Store::create(dir.path())?;
        store.write(|db| ensemble::init(db, &store.root))?;
        let mut lab = Self {
            _dir: dir,
            store,
            core: String::new(),
        };
        lab.core = lab.goal()?;
        Ok(lab)
    }

    fn goal(&self) -> Result<String> {
        let job = self.store.write(|db| {
            let sent = ingress::send(db, &json!({"text":"独立目标原始要求，不复制给新群"}))?;
            let task = field(&sent, "task_id");
            ensemble::capture(db, &self.store.root, task)?;
            Ok(
                db.query_row("SELECT id FROM jobs WHERE task_id=?", [task], |r| {
                    r.get::<_, String>(0)
                })?,
            )
        })?;
        self.start(&job)?;
        self.call(
            &job,
            "e0_goal_create",
            json!({"name":"跨群复现","goal":"核对独立证据"}),
        )?;
        Ok(job)
    }

    fn call(&self, job: &str, tool: &str, args: Value) -> Result<Value> {
        self.request(job, &id("CALL"), tool, args)
    }

    fn request(&self, job: &str, call: &str, tool: &str, args: Value) -> Result<Value> {
        ensemble::prepare_call(&self.store, job, call, tool, &args)?.run()
    }

    fn plan(&self, titles: &[&str]) -> Result<Vec<Value>> {
        let plan = self.call(
            &self.core,
            "e0_work_start",
            json!({"project":"资料","items":titles}),
        )?;
        Ok(plan["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v["item_id"].clone())
            .collect())
    }

    // 消息板认领不授予代派清单的权限。由协调者明确派出，再以认领的任务作为受限来源。
    fn assigned(&self, group: &str, item: &Value) -> Result<String> {
        let request = self.call(
            &self.core,
            "e0_task_delegate",
            json!({"item_id":item,"group":group,"text":"复测原帖中的材料","rev":1}),
        )?;
        self.receive(&request)
    }

    fn folder(&self, job: &str) -> Result<std::path::PathBuf> {
        let task = self.store.read(|db| {
            one(
                db,
                "SELECT t.* FROM tasks t JOIN jobs j ON j.task_id=t.id WHERE j.id=?",
                [job],
            )
        })?;
        Ok(e0d::environment::candidate(&self.store.root, &task))
    }

    fn group(&self, name: &str) -> Result<String> {
        self.create(&self.core, name, json!({}))
    }

    fn create(&self, job: &str, name: &str, scope: Value) -> Result<String> {
        let group = self.call(
            job,
            "e0_group_create",
            json!({"name":name,"mission":"完成独立复现","exit_when":"交付复现记录","temporary":false,
            "reason":"核查结果","work_scope":"当前目标","scope":scope}),
        )?;
        let key = field(&group, "id");
        fs::create_dir_all(self.store.root.join("work").join(key))?;
        self.store
            .write(|db| ensemble::prepared(db, &self.store.root, key))?;
        Ok(key.into())
    }

    fn start(&self, job: &str) -> Result<String> {
        self.store.write(|db| {
            let claimed = queue::claim(db, job, false)?;
            let prompt = ensemble::context(db, job)?;
            queue::begin(db, job, field(&claimed, "attempt_id"))?;
            Ok(prompt)
        })
    }

    fn finish(&self, job: &str) -> Result<()> {
        self.store.write(|db| {
            let attempt: String =
                db.query_row("SELECT attempt_id FROM jobs WHERE id=?", [job], |r| {
                    r.get(0)
                })?;
            assert!(queue::returned(db, job, &attempt, "已处理")?);
            assert!(!ensemble::finish(db, &self.store.root, job, "已处理")?);
            assert!(queue::delivered(db, job, &attempt)?);
            Ok(())
        })
    }

    fn contact(&self, group: &str) -> Result<String> {
        let direct = self.call(
            &self.core,
            "e0_group_message",
            json!({"group":group,"text":"核对目标"}),
        )?;
        let key = field(&direct, "target_job");
        self.start(key)?;
        Ok(key.into())
    }

    fn count(&self, kind: &str) -> Result<i64> {
        self.store.read(|db| {
            Ok(
                db.query_row("SELECT count(*) FROM events WHERE kind=?", [kind], |r| {
                    r.get(0)
                })?,
            )
        })
    }
}

fn notice(post: &Value, group: &str) -> String {
    post["deliveries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["group"] == group)
        .unwrap()["target_job"]
        .as_str()
        .unwrap()
        .into()
}

#[test]
fn direct_inbox_respects_goal_and_original_correspondents() -> Result<()> {
    let lab = Lab::new()?;
    let first = lab.group("发起群")?;
    let second = lab.group("接收群")?;
    let third = lab.group("其他群")?;
    let goal = lab.goal()?;
    let different = lab.create(&goal, "其他目标群", json!({}))?;
    let sender = lab.contact(&first)?;
    let outsider = lab.contact(&third)?;
    let args = json!({"group":second,"text":"优先核查误差区间"});
    let msg = lab.request(&sender, "direct", "e0_group_message", args.clone())?;
    assert_eq!(
        msg,
        lab.request(&sender, "direct", "e0_group_message", args)?
    );
    assert!(
        lab.request(
            &sender,
            "direct",
            "e0_group_message",
            json!({"group":second,"text":"另一次"})
        )
        .is_err()
    );
    assert!(
        lab.call(
            &sender,
            "e0_group_message",
            json!({"group":different,"text":"不能跨目标"})
        )
        .is_err()
    );
    let recipient = field(&msg, "target_job");
    let context = lab.start(recipient)?;
    assert!(context.contains("优先核查误差区间"));
    assert!(!context.contains("独立目标原始要求"));
    let read = json!({"kind":"message","id":msg["id"]});
    for job in [&sender[..], recipient] {
        let raw = lab.call(job, "e0_record_read", read.clone())?;
        assert_eq!(raw["text"], "优先核查误差区间");
    }
    assert!(lab.call(&outsider, "e0_record_read", read).is_err());
    let reply = json!({"group":first,"text":"已核对","reply_to":msg["id"]});
    assert!(
        lab.call(&outsider, "e0_group_message", reply.clone())
            .is_err()
    );
    let ack = lab.call(recipient, "e0_group_message", reply)?;
    lab.finish(&sender)?;
    assert!(lab.start(field(&ack, "target_job"))?.contains("已核对"));
    assert_eq!(lab.count("group.message")?, 4);
    assert_eq!(lab.count("group.received")?, 4);
    Ok(())
}

#[test]
fn targeted_visibility_forwarding_and_read_receipts_are_distinct() -> Result<()> {
    let lab = Lab::new()?;
    let first = lab.group("复现群")?;
    let second = lab.group("审阅群")?;
    let third = lab.group("未指定群")?;
    let other = lab.contact(&third)?;
    let disabled = lab.create(&lab.core, "不读消息板", json!({"board_read":false}))?;
    let disabled_job = lab.contact(&disabled)?;
    let readonly = lab.create(&lab.core, "只读消息板", json!({"board_write":false}))?;
    let readonly_job = lab.contact(&readonly)?;
    for kind in ["discovery", "result"] {
        let entry = lab.call(
            &lab.core,
            "e0_board_post",
            json!({"type":kind,"text":"不主动打扰"}),
        )?;
        assert_eq!(entry["deliveries"], json!([]));
    }
    assert!(
        lab.call(&disabled_job, "e0_board_search", json!({}))
            .is_err()
    );
    assert!(
        lab.call(
            &readonly_job,
            "e0_board_post",
            json!({"type":"discovery","text":"不能发布"})
        )
        .is_err()
    );
    assert!(
        lab.call(
            &lab.core,
            "e0_board_post",
            json!({"type":"help","text":"不可见","groups":[disabled]})
        )
        .is_err()
    );
    let discovery = json!({"type":"discovery","text":"仅私下复现下列步骤","groups":[first,second]});
    let post = lab.request(&lab.core, "publish", "e0_board_post", discovery.clone())?;
    assert_eq!(
        lab.request(&lab.core, "publish", "e0_board_post", discovery)?,
        post
    );
    assert_eq!(post["deliveries"].as_array().unwrap().len(), 2);
    let one_job = notice(&post, &first);
    let two_job = notice(&post, &second);
    assert!(lab.start(&one_job)?.contains("仅私下复现"));
    let query = json!({"type":"discovery","query":"私下复现"});
    assert_eq!(
        lab.call(&one_job, "e0_board_search", query.clone())?["posts"][0]["id"],
        post["id"]
    );
    assert_eq!(
        lab.call(&other, "e0_board_search", query)?["posts"],
        json!([])
    );
    let read = json!({"post":post["id"]});
    assert!(lab.call(&other, "e0_board_read", read.clone()).is_err());
    assert_eq!(lab.count("board.read")?, 0);
    let body = lab.request(&one_job, "read", "e0_board_read", read.clone())?;
    assert_eq!(
        lab.request(&one_job, "read", "e0_board_read", read.clone())?,
        body
    );
    assert_eq!(body["text"], "仅私下复现下列步骤");
    assert_eq!(lab.count("board.read")?, 1);
    assert_eq!(lab.count("receipt")?, 0);
    for groups in [json!([]), json!([third])] {
        assert!(
            lab.call(
                &one_job,
                "e0_board_post",
                json!({"source_id":post["id"],"groups":groups})
            )
            .is_err()
        );
    }
    let forward = lab.call(
        &one_job,
        "e0_board_post",
        json!({"source_id":post["id"],"groups":[second]}),
    )?;
    assert_eq!(forward["source_id"], post["id"]);
    let correction = lab.call(
        &one_job,
        "e0_board_reply",
        json!({"post":post["id"],"text":"第一步需更正","corrects":true}),
    )?;
    assert!(!notice(&correction, "core").is_empty());
    let body = lab.call(&lab.core, "e0_board_read", read)?;
    assert_eq!(body["text"], "仅私下复现下列步骤");
    assert_eq!(body["replies"][0]["corrects"], post["id"]);
    lab.store.write(|db| {
        db.execute(
            "UPDATE groups SET scope=? WHERE id=?",
            params![json!({"board_read":false}).to_string(), second],
        )?;
        Ok(())
    })?;
    assert!(!lab.start(&two_job)?.contains("仅私下复现"));
    let help = lab.call(
        &lab.core,
        "e0_board_post",
        json!({"type":"help","text":"谁能独立验证？"}),
    )?;
    let targets = help["deliveries"].as_array().unwrap();
    assert_eq!(targets.len(), 3);
    assert!(
        targets
            .iter()
            .all(|d| d["group"] != second && d["group"] != disabled)
    );
    Ok(())
}
impl Lab {
    fn work(&self, groups: &[&str]) -> Result<Value> {
        self.call(
            &self.core,
            "e0_board_post",
            json!({"type":"work","text":"独立复现材料，给出实际输出","groups":groups}),
        )
    }

    fn accept(&self, post: &Value, group: &str) -> Result<Value> {
        let job = notice(post, group);
        let context = self.start(&job)?;
        assert!(context.contains(field(post, "public_task")));
        let key = json!({"public_task":post["public_task"],"rev":post["rev"]});
        let claim = self.call(&job, "e0_task_claim", key.clone())?;
        assert_eq!(self.call(&job, "e0_task_claim", key)?["id"], claim["id"]);
        self.finish(&job)?;
        assert!(self.start(field(&claim, "job"))?.contains("接手的公开任务"));
        Ok(claim)
    }

    fn command(&self, job: &str, program: &str, arg: &str) -> Result<String> {
        let info = self.store.read(|db| {
            one(
                db,
                "SELECT j.member_id,j.attempt_id,j.task_id,t.group_id FROM jobs j
            JOIN tasks t ON t.id=j.task_id WHERE j.id=?",
                [job],
            )
        })?;
        let cwd = self.folder(job)?;
        let output = Command::new("/bin/sh")
            .args(["-c", program, "--", arg])
            .current_dir(&cwd)
            .env_clear()
            .env("PATH", "/bin:/usr/bin")
            .output()?;
        let stdout = String::from_utf8(output.stdout)?;
        self.store.write(|db|{
            event(db,"receipt",field(&info,"task_id"),field(&info,"member_id"),json!({
                "stage":"completed","attempt_id":info["attempt_id"],"action_id":id("CMD"),
                "item":{"type":"commandExecution","status":"completed","command":program,"cwd":cwd,
                    "exitCode":output.status.code(),"aggregatedOutput":stdout}
            }))
        })
    }

    // 两个角色只得到帖子号。只解析约定的十进制参数，不能把帖子正文当作命令。
    fn reproduce(&self, job: &str, post: &str, verify: bool) -> Result<(String, String)> {
        let body = self.call(job, "e0_board_read", json!({"post":post}))?;
        assert_eq!(body["id"], post);
        assert_eq!(body["state"], if verify { "result" } else { "claimed" });
        let input = field(&body, "text")
            .strip_prefix("取整数 ")
            .and_then(|s| s.strip_suffix("，乘以 7 后加 3，将十进制结果写入 answer.txt。"))
            .context("未读到本次复现步骤")?
            .parse::<u32>()?;
        let command = if verify {
            // 另用 awk 按原帖重算。候选不符、缺行或多行均不通过。
            format!(
                "awk -v n={input} 'BEGIN {{x=n*7+3}} $0==x {{print x; ok=1}} END {{exit !(ok && NR==1)}}' answer.txt"
            )
        } else {
            format!("printf '%s\\n' \"$(({input} * 7 + 3))\" | tee answer.txt")
        };
        let receipt = self.command(job, &command, "")?;
        let row = self.store.read(|db| {
            one(
                db,
                "SELECT json_extract(c.data,'$.item.exitCode') code,
                        json_extract(c.data,'$.item.aggregatedOutput') output
                 FROM events c JOIN events r ON r.task_id=c.task_id AND r.member_id=c.member_id
                 WHERE c.id=? AND c.kind='receipt' AND r.kind='board.read' AND r.seq<c.seq
                   AND json_extract(r.data,'$.read_of')=?",
                params![receipt, post],
            )
        })?;
        assert_eq!(row["code"], 0);
        Ok((receipt, field(&row, "output").to_owned()))
    }

    fn change_goal(&self, public: &str) -> Result<Value> {
        self.store.write(|db|{
            let goal:String=db.query_row("SELECT goal_id FROM tasks WHERE id=?",[public],|r|r.get(0))?;
            e0d::control::apply(db,&self.store.root,&json!({"id":goal,"action":"goal","text":"重新评估材料","rev":1}))?;
            one(db,"SELECT b.*,t.rev task_rev,t.goal_rev,(SELECT count(*) FROM jobs WHERE task_id=t.id) AS jobs FROM board_public b
                JOIN tasks t ON t.id=b.public_task WHERE b.public_task=?",[public])
        })
    }

    fn next_job(&self, task: &str) -> Result<String> {
        self.store.read(|db| {
            Ok(db.query_row(
                "SELECT id FROM jobs WHERE task_id=? AND state='queued' AND kind='reconsider'",
                [task],
                |r| r.get(0),
            )?)
        })
    }

    fn submit(&self, group: &str, job: &str) -> Result<String> {
        let folder = self.folder(job)?;
        assert!(
            folder == e0d::environment::work(&self.store.root, group)
                || folder.starts_with(self.store.root.join("trees"))
        );
        let path = folder.join("proof.txt");
        fs::write(path, "复现通过")?;
        let result = self.call(
            job,
            "e0_result_submit",
            json!({"text":"可复核结果","evidence":"已输出本次结果","path":"proof.txt"}),
        )?;
        Ok(field(&result, "artifact").to_string())
    }

    fn verify(&self, job: &str, artifact: &str, verdict: &str) -> Result<Value> {
        let request = self.call(
            job,
            "e0_verify_request",
            json!({"text":"核查材料","artifact":artifact}),
        )?;
        let verifier = field(&request, "job_id");
        self.start(verifier)?;
        let receipt = self.command(verifier, "cat proof.txt", "")?;
        let result = self.call(
            verifier,
            "e0_verification_submit",
            json!({"method":"重新读取","expected":"复现通过",
            "observed":"复现通过","scope":"本次候选","gaps":"无","verdict":verdict}),
        )?;
        assert_eq!(result["receipts"][0]["id"], receipt);
        assert_eq!(result["verdict"], verdict);
        self.finish(verifier)?;
        Ok(result)
    }
}

#[test]
fn finished_group_can_claim_the_revised_goal_without_repeating_an_unsettled_effect() -> Result<()> {
    let lab = Lab::new()?;
    let group = lab.group("复测群")?;
    let work = lab.work(&[&group])?;
    let public = field(&work, "public_task");
    let first = lab.accept(&work, &group)?;
    let job = field(&first, "job");
    let action = json!({"public_task":public,"purpose":"发出结果通知"});
    let pending = lab.call(job, "e0_effect_claim", action.clone())?;
    assert_eq!(pending["execute"], true);
    lab.finish(job)?;
    let observer = lab.contact(&group)?;
    let task = lab
        .store
        .read(|db| one(db, "SELECT task_id FROM jobs WHERE id=?", [&observer]))?;
    let old = json!({"public_task":public,"rev":first["rev"]});
    let same = lab.call(&observer, "e0_task_claim", old.clone())?;
    assert_eq!(same["task"], first["task"]);
    let updated = lab.change_goal(public)?;
    let reconsider = lab.next_job(field(&task, "task_id"))?;
    lab.start(&reconsider)?;
    assert!(lab.call(&reconsider, "e0_task_claim", old).is_err());
    let args = json!({"public_task":public,"rev":updated["rev"]});
    let fresh = lab.call(&reconsider, "e0_task_claim", args.clone())?;
    assert_ne!(fresh["task"], first["task"], "新目标复用了已经结束的旧任务");
    assert_eq!(fresh["claims"].as_array().unwrap().len(), 1);
    assert_eq!(
        lab.call(&reconsider, "e0_task_claim", args)?["id"],
        fresh["id"]
    );
    assert_eq!(lab.count("board.claimed")?, 2);
    assert_eq!(lab.count("board.withdrawn")?, 1);
    let jobs = lab.store.read(|db| {
        query(
            db,
            "SELECT t.goal_rev,t.state,c.active
        FROM board_claims c JOIN tasks t ON t.id=c.task_id WHERE c.public_task=? ORDER BY c.rowid",
            [public],
        )
    })?;
    assert_eq!(
        jobs,
        vec![
            json!({"goal_rev":1,"state":"done","active":0}),
            json!({"goal_rev":2,"state":"queued","active":1})
        ]
    );
    lab.finish(&reconsider)?;
    let next = field(&fresh, "job");
    lab.start(next)?;
    let inherited = lab.call(next, "e0_effect_claim", action)?;
    assert_eq!(inherited["intent"], pending["intent"]);
    assert_eq!(inherited["execute"], false);
    Ok(())
}

#[test]
fn goal_change_withdraws_once_and_keeps_read_receipts_across_restart() -> Result<()> {
    let lab = Lab::new()?;
    let group = lab.group("接手核查")?;
    let work = lab.work(&[&group])?;
    let old = lab.accept(&work, &group)?;
    let job = field(&old, "job");
    lab.call(job, "e0_board_read", json!({"post":work["id"]}))?;
    lab.finish(job)?;
    lab.change_goal(field(&work, "public_task"))?;
    assert_eq!(lab.count("board.withdrawn")?, 1);
    lab.store.write(|db| ensemble::init(db, &lab.store.root))?;
    let saved = lab.store.read(|db| {
        one(
            db,
            "SELECT b.state,c.active,t.goal_rev
        FROM board_public b JOIN board_claims c USING(public_task) JOIN tasks t ON t.id=c.task_id
        WHERE c.id=?",
            [field(&old, "id")],
        )
    })?;
    assert_eq!(saved, json!({"state":"pending","active":0,"goal_rev":1}));
    assert_eq!(lab.count("board.withdrawn")?, 1);
    assert_eq!(lab.count("board.claimed")?, 1);
    assert_eq!(lab.count("board.read")?, 1);
    Ok(())
}

#[test]
fn parallel_claims_notify_actual_participants_and_goal_change_invalidates_evidence() -> Result<()> {
    let lab = Lab::new()?;
    let a = lab.group("独立复测")?;
    let b = lab.group("并行复测")?;
    let c = lab.group("尚未接手")?;
    let input = 100_000 + uuid::Uuid::new_v4().as_u128() % 900_000;
    let steps = format!("取整数 {input}，乘以 7 后加 3，将十进制结果写入 answer.txt。");
    let work = lab.call(
        &lab.core,
        "e0_board_post",
        json!({"type":"work","text":steps,"groups":[a,b,c]}),
    )?;
    let public = field(&work, "public_task");
    let first = lab.accept(&work, &a)?;
    let second = lab.accept(&work, &b)?;
    assert_ne!(first["task"], second["task"]);
    assert_eq!(second["claims"].as_array().unwrap().len(), 2);
    assert_eq!(lab.count("board.claimed")?, 2);
    let job = field(&first, "job");
    let post = json!({"post":work["id"]});
    let outsider = lab.contact(&lab.group("未获授权")?)?;
    assert!(lab.call(&outsider, "e0_board_read", post.clone()).is_err());
    let (receipt, output) = lab.reproduce(job, field(&work, "id"), false)?;
    assert_eq!(output, format!("{}\n", input * 7 + 3));
    let candidate = lab.call(
        job,
        "e0_result_submit",
        json!({"text":"按原帖计算","evidence":output,"path":"answer.txt"}),
    )?;
    let artifact = field(&candidate, "artifact");
    let saved = lab
        .store
        .read(|db| one(db, "SELECT path FROM artifacts WHERE id=?", [artifact]))?;
    assert_eq!(fs::read_to_string(field(&saved, "path"))?, output);
    let result = lab.call(
        job,
        "e0_board_reply",
        json!({"post":work["id"],"text":"已复现，等待复核",
        "artifact":artifact,"refs":[{"kind":"event","id":receipt}]}),
    )?;
    assert_eq!(result["state"], "result");
    assert_eq!(result["deliveries"].as_array().unwrap().len(), 2);
    assert!(!notice(&result, "core").is_empty());
    assert!(!notice(&result, &b).is_empty());
    let request = lab.call(
        job,
        "e0_verify_request",
        json!({"text":"按原帖另行复算并核对候选","artifact":artifact}),
    )?;
    let verifier = field(&request, "job_id");
    lab.start(verifier)?;
    let (check, observed) = lab.reproduce(verifier, field(&work, "id"), true)?;
    let authors = lab.store.read(|db| {
        one(
            db,
            "SELECT count(DISTINCT member_id) n FROM events
             WHERE kind='receipt' AND task_id=? AND id IN (?,?)",
            params![field(&first, "task"), receipt, check],
        )
    })?;
    assert_eq!(authors["n"], 2);
    assert_eq!(observed, output);
    let v = lab.call(
        verifier,
        "e0_verification_submit",
        json!({"method":"读取原帖，用 awk 重算","expected":output,"observed":observed,
            "scope":"answer.txt","gaps":"无","verdict":"supported"}),
    )?;
    assert_eq!(v["artifact"], artifact);
    assert_eq!(v["receipts"][0]["id"], check);
    assert_eq!(v["verdict"], "supported");
    lab.finish(verifier)?;
    let args =
        json!({"post":work["id"],"text":"独立验证通过","artifact":artifact,"verification":v["id"]});
    let verified = lab.call(job, "e0_board_reply", args.clone())?;
    assert_eq!(verified["state"], "verified");
    assert_eq!(verified["deliveries"].as_array().unwrap().len(), 2);
    assert!(!notice(&verified, "core").is_empty());
    assert!(!notice(&verified, &b).is_empty());
    assert_eq!(lab.count("board.result")?, 2);
    let pending=lab.store.read(|db|query(db,"SELECT m.post_id,m.read_by,j.state FROM group_messages m JOIN jobs j ON j.id=m.target_job
        WHERE m.to_group=? AND m.kind='reply'",[&b]))?;
    assert_eq!(pending.len(), 2);
    assert!(
        pending
            .iter()
            .all(|v| v["read_by"] == "" && v["state"] == "queued")
    );
    lab.finish(field(&second, "job"))?;
    assert!(lab.start(&notice(&result, &b))?.contains("独立验证通过"));
    let update = lab.change_goal(public)?;
    assert_eq!(update["state"], "claimed");
    assert_eq!(update["min_rev"], update["rev"]);
    assert_eq!(update["goal_rev"], 2);
    assert_eq!(update["jobs"], 0);
    let task = field(&first, "task");
    let retry = lab.next_job(task)?;
    lab.start(&retry)?;
    assert!(lab.call(&retry, "e0_board_reply", args.clone()).is_err());
    assert!(
        lab.call(
            &retry,
            "e0_board_reply",
            json!({"post":work["id"],"text":"旧候选","artifact":artifact})
        )
        .is_err()
    );
    assert!(
        lab.call(
            &retry,
            "e0_memory_write",
            json!({"topic":"旧的证据","scope":"本目标","text":"不再适用","verification":v["id"]})
        )
        .is_err()
    );
    assert_eq!(lab.call(&retry, "e0_board_read", post)?["state"], "claimed");
    let old_job = notice(&work, &c);
    let old_task: String = lab.store.read(|db| {
        Ok(
            db.query_row("SELECT task_id FROM jobs WHERE id=?", [old_job], |r| {
                r.get(0)
            })?,
        )
    })?;
    let new_claim = lab.next_job(&old_task)?;
    assert!(lab.start(&new_claim)?.contains(public));
    assert!(
        lab.call(
            &new_claim,
            "e0_task_claim",
            json!({"public_task":public,"rev":verified["rev"]})
        )
        .is_err()
    );
    let fresh = lab.call(
        &new_claim,
        "e0_task_claim",
        json!({"public_task":public,"rev":update["rev"]}),
    )?;
    assert_eq!(fresh["claims"].as_array().unwrap().len(), 2);
    assert!(
        fresh["claims"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["task_id"] == first["task"])
    );
    assert!(
        fresh["claims"]
            .as_array()
            .unwrap()
            .iter()
            .all(|v| v["task_id"] != second["task"])
    );
    Ok(())
}

#[test]
fn memory_and_board_replies_use_the_verified_tasks_tree() -> Result<()> {
    let lab = Lab::new()?;
    let group = lab.group("复核群")?;
    let work = lab.work(&[&group])?;
    let first = lab.accept(&work, &group)?;
    let job = field(&first, "job");
    let dir = lab.store.root.join("trees").join(field(&first, "task"));
    fs::create_dir_all(dir.join("node_modules/pkg"))?;
    let file = dir.join("node_modules/pkg/index.js");
    fs::write(&file, "原文件")?;
    lab.store.write(|db| {
        db.execute(
            "UPDATE tasks SET worktree=id WHERE id=?",
            [field(&first, "task")],
        )?;
        Ok(())
    })?;
    let ask = lab.call(job, "e0_verify_request", json!({"text":"只复核工作树"}))?;
    let verifier = field(&ask, "job_id");
    lab.start(verifier)?;
    lab.command(verifier, "cat \"$1\"", file.to_str().unwrap())?;
    let proof = lab.call(
        verifier,
        "e0_verification_submit",
        json!({
        "method":"读取文件","expected":"原文件","observed":"原文件",
        "scope":"工作树","gaps":"无","verdict":"supported"}),
    )?;
    assert_eq!(proof["verdict"], "supported");
    let other = lab.contact(&group)?;
    let memory = json!({"topic":"输入","scope":"依赖目录","text":"确认原文件",
        "groups":[group],"verification":proof["id"]});
    let reply = json!({"post":work["id"],"text":"复核通过","verification":proof["id"]});
    let first_write =
        ensemble::prepare_call(&lab.store, &other, "first", "e0_memory_write", &memory)?;
    // 重写相同内容和新增 .git 管理文件都不改变复核依据。
    fs::write(&file, "原文件")?;
    fs::create_dir(dir.join(".git"))?;
    fs::write(dir.join(".git/HEAD"), "内部记录")?;
    first_write.run()?;
    lab.call(job, "e0_board_reply", reply.clone())?;
    let pending = ensemble::prepare_call(&lab.store, &other, "later", "e0_memory_write", &memory)?;
    fs::write(file, "新文件")?;
    assert!(
        pending
            .run()
            .unwrap_err()
            .to_string()
            .contains("复核后候选已更改")
    );
    assert!(
        lab.call(job, "e0_board_reply", reply)
            .unwrap_err()
            .to_string()
            .contains("复核后候选已更改")
    );
    assert_eq!(lab.count("memory.written")?, 1);
    assert_eq!(lab.count("board.result")?, 1);
    Ok(())
}

#[test]
fn verified_goal_memory_keeps_conflicting_versions_and_read_boundaries() -> Result<()> {
    let lab = Lab::new()?;
    let a = lab.group("复核群")?;
    let b = lab.group("共享群")?;
    let c = lab.group("其他群")?;
    let work = lab.work(&[&a, &b])?;
    let first = lab.accept(&work, &a)?;
    let job = field(&first, "job");
    let second = lab.accept(&work, &b)?;
    let other = lab.contact(&c)?;
    let artifact = lab.submit(&a, job)?;
    let mut write = json!({"topic":"重跑方法","scope":"同一输入","text":"运行产生相同输出","groups":[b],"verification":"不存在的复核"});
    assert!(lab.call(job, "e0_memory_write", write.clone()).is_err());
    let proof = lab.verify(job, &artifact, "supported")?;
    write["verification"] = proof["id"].clone();
    for wider in [json!([]), json!([c])] {
        let mut attempted = write.clone();
        attempted["groups"] = wider.clone();
        assert!(lab.call(job, "e0_memory_write", attempted).is_err());
        assert!(
            lab.call(
                job,
                "e0_board_post",
                json!({"type":"result","text":"扩大原任务范围",
            "groups":wider,"refs":[{"kind":"artifact","id":artifact}]})
            )
            .is_err()
        );
    }
    let entry = lab.call(job, "e0_memory_write", write.clone())?;
    let read = json!({"id":entry["id"]});
    assert!(lab.call(&other, "e0_memory_read", read.clone()).is_err());
    assert_eq!(
        lab.call(&other, "e0_memory_search", json!({}))?["memories"],
        json!([])
    );
    assert_eq!(
        lab.call(
            field(&second, "job"),
            "e0_memory_search",
            json!({"query":"重跑"})
        )?["memories"][0]["id"],
        entry["id"]
    );
    assert_eq!(lab.count("memory.read")?, 0);
    let view = lab.call(field(&second, "job"), "e0_memory_read", read.clone())?;
    assert_eq!(view["evidence"]["receipts"][0], proof["receipts"][0]["id"]);
    assert_eq!(lab.count("memory.read")?, 1);
    let reference = json!({"kind":"memory","id":entry["id"]});
    assert!(
        lab.call(
            job,
            "e0_board_post",
            json!({"type":"discovery","text":"不可公开","refs":[reference]})
        )
        .is_err()
    );
    let share = lab.call(
        job,
        "e0_board_post",
        json!({"type":"discovery","text":"指向已核对的记录","groups":[b],"refs":[reference]}),
    )?;
    assert_eq!(
        lab.call(
            field(&second, "job"),
            "e0_board_search",
            json!({"ref":reference})
        )?["posts"][0]["id"],
        share["id"]
    );
    write["supersedes"] = entry["id"].clone();
    write["groups"] = json!([c]);
    assert!(lab.call(job, "e0_memory_write", write.clone()).is_err());
    let contrary = lab.verify(job, &artifact, "contradicted")?;
    write["verification"] = contrary["id"].clone();
    write["groups"] = json!([b]);
    write["text"] = json!("另一种输入出现相反证据");
    let correction = lab.call(job, "e0_memory_write", write)?;
    let old = lab.call(job, "e0_memory_read", read)?;
    assert_eq!(old["text"], "运行产生相同输出");
    assert_eq!(old["related"][0]["id"], correction["id"]);
    assert_eq!(old["related"][0]["verdict"], "contradicted");
    Ok(())
}
#[test]
fn unresolved_external_action_survives_handoff_and_only_happens_once() -> Result<()> {
    let lab = Lab::new()?;
    let external = tempfile::tempdir()?;
    let counter = external.path().join("counter");
    let path = counter.to_str().context("测试路径无效")?;
    let first = lab.group("先行方")?;
    let second = lab.group("并行方")?;
    let next = lab.group("接管方")?;
    let work = lab.work(&[&first, &second, &next])?;
    let a = lab.accept(&work, &first)?;
    let b = lab.accept(&work, &second)?;
    let active = field(&a, "job");
    let other = field(&b, "job");
    let input = json!({"public_task":work["public_task"],"purpose":"通知   Test "});
    let claim = lab.request(active, "external", "e0_effect_claim", input.clone())?;
    let intent = field(&claim, "intent");
    assert_eq!(claim["execute"], true);
    let append = format!(
        r#"printf '%s\n' '{{"intent":"{intent}","applied":true}}' >> "$1" && tail -n 1 "$1""#
    );
    let receipt = lab.command(active, &append, path)?;
    // 外部写入已完成，发起方在确认前失联。重开数据库并以同一请求号重取不会再授执行权。
    let store = Store::create(&lab.store.root)?;
    let retry = store.write(|db| {
        ensemble::call(
            db,
            &store.root,
            active,
            "external",
            "e0_effect_claim",
            &input,
        )
    })?;
    assert_eq!(retry["intent"], intent);
    assert_eq!(retry["state"], "unknown");
    assert_eq!(retry["execute"], false);
    let equivalent = json!({"public_task":work["public_task"],"purpose":" 通知 test"});
    let again = lab.call(other, "e0_effect_claim", equivalent.clone())?;
    assert_eq!(again["intent"], intent);
    assert_eq!(again["execute"], false);
    assert!(
        lab.call(
            other,
            "e0_effect_resolve",
            json!({"intent":intent,"receipt":receipt})
        )
        .is_err()
    );
    let handoff = lab.call(
        &lab.core,
        "e0_group_handoff",
        json!({"task":a["task"],"group":next,
        "rev":1,"reason":"转给接管方核对未决动作","mode":"transfer"}),
    )?;
    let successor = field(&handoff, "job_id");
    lab.start(successor)?;
    let transferred = lab.call(
        successor,
        "e0_task_claim",
        json!({"delegation":handoff["id"],"rev":handoff["rev"]}),
    )?;
    assert_eq!(transferred["effects"][0]["intent"], intent);
    assert!(lab.call(active, "e0_effect_claim", input.clone()).is_err());
    let pending = lab.call(successor, "e0_effect_claim", input.clone())?;
    assert_eq!(pending["intent"], intent);
    assert_eq!(pending["execute"], false);
    assert_eq!(pending["state"], "unknown");
    let context = lab.store.write(|db| ensemble::context(db, successor))?;
    assert!(context.contains(intent));
    let misleading = lab.command(
        successor,
        &format!(r#": '{{"intent":"{intent}","applied":true}}'; printf '查无结果'"#),
        "",
    )?;
    assert!(
        lab.call(
            successor,
            "e0_effect_resolve",
            json!({"intent":intent,"receipt":misleading})
        )
        .is_err()
    );
    let failed = lab.command(successor, "cat \"$1\"; exit 1", path)?;
    assert!(
        lab.call(
            successor,
            "e0_effect_resolve",
            json!({"intent":intent,"receipt":failed})
        )
        .is_err()
    );
    let mixed = lab.command(
        successor,
        &format!(r#"cat "$1"; printf '%s\n' '{{"intent":"{intent}","applied":false}}'"#),
        path,
    )?;
    assert!(
        lab.call(
            successor,
            "e0_effect_resolve",
            json!({"intent":intent,"receipt":mixed})
        )
        .is_err()
    );
    let confirmed = lab.command(successor, "cat \"$1\"", path)?;
    let settled = lab.call(
        successor,
        "e0_effect_resolve",
        json!({"intent":intent,"receipt":confirmed}),
    )?;
    assert_eq!(settled["state"], "applied");
    assert_eq!(settled["receipt"], confirmed);
    for job in [successor, other] {
        let request = lab.call(job, "e0_effect_claim", equivalent.clone())?;
        if request["execute"] == true {
            lab.command(job, &append, path)?;
        }
        assert_eq!(request["intent"], intent);
        assert_eq!(request["state"], "applied");
    }
    let count = fs::read_to_string(counter)?.lines().count();
    assert_eq!(count, 1);
    assert_eq!(lab.count("effect.claimed")?, 1);
    assert_eq!(lab.count("effect.resolved")?, 1);
    assert_eq!(lab.count("board.withdrawn")?, 1);
    assert_eq!(lab.count("task.transferred")?, 1);
    println!("并行尝试与换人对账完成，实际外部计数为 {count}");
    Ok(())
}

#[test]
fn simultaneous_attempts_only_retry_on_evidence_of_no_effect() -> Result<()> {
    use std::{sync::Barrier, thread};
    let lab = Lab::new()?;
    let a = lab.group("尝试一")?;
    let b = lab.group("尝试二")?;
    let work = lab.work(&[&a, &b])?;
    let first = lab.accept(&work, &a)?;
    let second = lab.accept(&work, &b)?;
    let left = field(&first, "job");
    let right = field(&second, "job");
    let args = json!({"public_task":work["public_task"],"purpose":"只向指定目标提交一次"});
    let race = || -> Result<(_, _)> {
        let gate = Barrier::new(2);
        let run = |job: &str| {
            gate.wait();
            lab.call(job, "e0_effect_claim", args.clone())
        };
        thread::scope(|s| {
            let x = s.spawn(|| run(left));
            let y = s.spawn(|| run(right));
            Ok((x.join().unwrap()?, y.join().unwrap()?))
        })
    };
    let (one, two) = race()?;
    assert_eq!(one["intent"], two["intent"]);
    assert_ne!(one["execute"], two["execute"]);
    let (holder, other) = if one["execute"] == true {
        (left, right)
    } else {
        (right, left)
    };
    let intent = field(&one, "intent");
    let absent =
        format!(r#"test ! -e missing && printf '%s\n' '{{"intent":"{intent}","applied":false}}'"#);
    let too_early = lab.command(other, &absent, "")?;
    assert!(
        lab.call(
            other,
            "e0_effect_resolve",
            json!({"intent":intent,"receipt":too_early})
        )
        .is_err()
    );
    let checked = lab.command(holder, &absent, "")?;
    let confirmed = lab.call(
        holder,
        "e0_effect_resolve",
        json!({"intent":intent,"receipt":checked}),
    )?;
    assert_eq!(confirmed["state"], "not_applied");
    let (three, four) = race()?;
    assert_eq!(three["intent"], intent);
    assert_eq!(four["intent"], intent);
    assert_ne!(three["execute"], four["execute"]);
    assert!(
        lab.call(
            holder,
            "e0_effect_resolve",
            json!({"intent":intent,"receipt":checked})
        )
        .is_err()
    );
    assert_eq!(lab.count("effect.claimed")?, 2);
    Ok(())
}
#[test]
fn narrowing_parent_scope_applies_to_unread_summaries_and_replayed_requests() -> Result<()> {
    let lab = Lab::new()?;
    let parent = lab.group("上级群")?;
    let parent_job = lab.contact(&parent)?;
    let child = lab.create(&parent_job, "接收群", json!({}))?;
    let post = lab.call(
        &lab.core,
        "e0_board_post",
        json!({"type":"discovery","groups":[child],"text":"限接收群的核查条件"}),
    )?;
    let reader = notice(&post, &child);
    lab.start(&reader)?;
    let read = json!({"post":post["id"]});
    let search = json!({"query":"核查条件"});
    lab.request(&reader, "read", "e0_board_read", read.clone())?;
    lab.request(&reader, "search", "e0_board_search", search.clone())?;
    lab.store.write(|db| {
        db.execute("UPDATE groups SET scope=json_set(scope,'$.board_read',json('false'),'$.board_write',json('false')) WHERE id=?",[&parent])?;
        Ok(())
    })?;
    assert!(lab.request(&reader, "read", "e0_board_read", read).is_err());
    assert!(
        lab.request(&reader, "search", "e0_board_search", search)
            .is_err()
    );
    assert!(
        lab.call(
            &reader,
            "e0_board_post",
            json!({"type":"result","text":"不应发布"})
        )
        .is_err()
    );
    let refreshed = lab.store.write(|db| ensemble::context(db, &reader))?;
    assert!(!refreshed.contains("限接收群的核查条件"));
    assert_eq!(lab.count("board.read")?, 1);
    let help = lab.call(
        &lab.core,
        "e0_board_post",
        json!({"type":"help","text":"授权变更后重算接收方"}),
    )?;
    assert_eq!(help["deliveries"], json!([]));
    assert!(
        lab.call(
            &reader,
            "e0_group_message",
            json!({"group":"core","text":"保留直接沟通"})
        )
        .is_ok()
    );
    Ok(())
}

#[test]
fn releasing_claimant_reopens_registration_and_preserves_undecided_effect() -> Result<()> {
    let lab = Lab::new()?;
    let group = lab.call(
        &lab.core,
        "e0_group_create",
        json!({"item_id":lab.plan(&["复测一次"])?[0],"name":"临时协作群","mission":"复测一次",
        "work_scope":"本目标","reason":"补充结果","temporary":true,"exit_when":"留存证据"}),
    )?;
    let g = field(&group, "id");
    fs::create_dir_all(lab.store.root.join("work").join(g))?;
    lab.store
        .write(|db| ensemble::prepared(db, &lab.store.root, g))?;
    let next = lab.group("后续群")?;
    let work = lab.work(&[g, &next])?;
    let claim = lab.accept(&work, g)?;
    let job = field(&claim, "job");
    let op = json!({"public_task":work["public_task"],"purpose":"通知指定接收方"});
    let intent = lab.call(job, "e0_effect_claim", op.clone())?;
    lab.finish(job)?;
    lab.call(
        &lab.core,
        "e0_group_release",
        json!({"group":g,"reason":"本轮已结束"}),
    )?;
    let tasks = lab
        .store
        .read(|db| query(db, "SELECT * FROM tasks WHERE group_id=? AND public=0", [g]))?;
    for t in tasks {
        e0d::environment::cleanup(&lab.store, &t)?;
    }
    lab.store.write(ensemble::settle)?;
    let post = lab.call(&lab.core, "e0_board_read", json!({"post":work["id"]}))?;
    assert_eq!(post["claims"], json!([]));
    assert_eq!(post["state"], "pending");
    assert_eq!(lab.count("board.withdrawn")?, 1);
    let later = lab.accept(&work, &next)?;
    let inherited = lab.call(field(&later, "job"), "e0_effect_claim", op)?;
    assert_eq!(inherited["intent"], intent["intent"]);
    assert_eq!(inherited["execute"], false);
    assert_eq!(inherited["state"], "unknown");
    Ok(())
}
#[test]
fn handoff_cannot_expose_a_private_assignment_or_its_materials() -> Result<()> {
    let lab = Lab::new()?;
    let items = lab.plan(&["受限复测", "独立复核", "附带原成果"])?;
    let a = lab.group("受限接手方")?;
    let b = lab.group("获准继任方")?;
    let other = lab.group("无查看权限")?;
    let work = lab.work(&[&a, &b])?;
    let claim = lab.accept(&work, &a)?;
    let job = field(&claim, "job");
    let artifact = lab.submit(&a, job)?;
    let outgoing = lab.count("group.message")?;
    let transfer =
        json!({"task":claim["task"],"group":other,"mode":"transfer","reason":"试图转交","rev":1});
    assert!(lab.call(&lab.core, "e0_group_handoff", transfer).is_err());
    assert!(
        lab.call(
            job,
            "e0_task_delegate",
            json!({"item_id":items[0],"group":other,"text":"请复测","rev":1})
        )
        .is_err()
    );
    assert_eq!(lab.count("group.message")?, outgoing);
    let independent = lab.assigned(&a, &items[1])?;
    assert!(
        lab.call(
            &independent,
            "e0_task_delegate",
            json!({"item_id":items[2],"group":other,"text":"附带原成果","materials":[artifact],"rev":1})
        )
        .is_err()
    );
    let accepted = lab.call(
        &lab.core,
        "e0_group_handoff",
        json!({"task":claim["task"],"group":b,"mode":"transfer",
        "reason":"交给原帖指定的群","rev":1}),
    )?;
    let next = field(&accepted, "job_id");
    lab.start(next)?;
    lab.store.write(|db| {
        db.execute(
            "UPDATE groups SET scope=json_set(scope,'$.board_read',json('false')) WHERE id=?",
            [&b],
        )?;
        Ok(())
    })?;
    assert!(
        lab.call(
            next,
            "e0_task_claim",
            json!({"delegation":accepted["id"],"rev":accepted["rev"]})
        )
        .is_err()
    );
    assert_eq!(lab.count("task.transferred")?, 0);
    assert_eq!(lab.count("board.withdrawn")?, 0);
    assert!(
        lab.call(job, "e0_board_read", json!({"post":work["id"]}))
            .is_ok()
    );
    Ok(())
}
#[test]
fn observation_uses_source_bodies_without_creating_reads_or_wakeups() -> Result<()> {
    let lab = Lab::new()?;
    let group = lab.group("接收群")?;
    let body = "原件由业务表保存";
    let post = lab.call(
        &lab.core,
        "e0_board_post",
        json!({"type":"work","text":body,"groups":[group]}),
    )?;
    let claim = lab.accept(&post, &group)?;
    let direct = lab.call(
        &lab.core,
        "e0_group_message",
        json!({"group":group,"text":"请对比原件"}),
    )?;
    let job = field(&claim, "job");
    let read = lab.call(job, "e0_board_read", json!({"post":post["id"]}))?;
    let answer = lab.call(
        job,
        "e0_board_reply",
        json!({"post":post["id"],"text":"已收到复测材料"}),
    )?;
    let prior = || {
        lab.store.read(|db|one(db,"SELECT (SELECT count(*) FROM events) events,
        (SELECT count(*) FROM jobs) jobs,(SELECT count(*) FROM events WHERE kind='board.read') board_reads,
        (SELECT count(*) FROM group_messages WHERE read_by<>'') inbox",[]))
    };
    let before = prior()?;
    let observe = |args: &Value| e0d::observer::query(&lab.store, args);
    let overview = observe(&json!({"kind":"network","goal_id":read["goal_id"],"boards":true}))?;
    let board = &overview["boards"][0];
    assert_eq!(board["posts"], 1);
    assert_eq!(board["replies"], 1);
    assert_eq!(board["pending"], 0);
    assert_eq!(board["claimed"], 1);
    let thread = observe(&json!({"kind":"board","goal_id":read["goal_id"],"post_id":post["id"]}))?;
    assert_eq!(thread["post"]["text"], body);
    assert_eq!(thread["post"]["status"], "已接手");
    assert_eq!(thread["replies"][0]["id"], answer["id"]);
    assert_eq!(thread["claims"][0]["task_id"], claim["task"]);
    assert_eq!(thread["reads"].as_array().unwrap().len(), 1);
    let edge =
        observe(&json!({"kind":"edge","goal_id":read["goal_id"],"source":"core","target":group}))?;
    assert_eq!(edge["total"], 3);
    let messages = edge["messages"].as_array().unwrap();
    assert!(
        messages
            .iter()
            .any(|m| m["id"] == direct["id"] && m["text"] == "请对比原件")
    );
    assert!(
        messages
            .iter()
            .any(|m| m["post_id"] == post["id"] && m["text"] == body)
    );
    assert!(
        messages
            .iter()
            .any(|m| m["post_id"] == answer["id"] && m["text"] == "已收到复测材料")
    );
    let duplicate=lab.store.read(|db|one(db,"SELECT count(*) n FROM events
        WHERE kind IN ('group.message','board.posted') AND (json_extract(data,'$.text') IS NOT NULL OR length(json_extract(data,'$.sha256'))<>64)",[]))?;
    assert_eq!(duplicate["n"], 0);
    assert_eq!(before, prior()?);
    Ok(())
}
#[test]
fn reconsider_restores_read_and_pending_direct_messages_without_double_receipt() -> Result<()> {
    let lab = Lab::new()?;
    let prior = lab.group("已收件群")?;
    let waiting = lab.group("待收件群")?;
    let direct = |recipient: &str, text: &str| {
        lab.call(
            &lab.core,
            "e0_group_message",
            json!({"group":recipient,"text":text}),
        )
    };
    let first = direct(&prior, "原始复现条件甲")?;
    let second = direct(&waiting, "原始复现条件乙")?;
    let original = field(&first, "target_job");
    assert!(lab.start(original)?.contains("原始复现条件甲"));
    assert_eq!(lab.count("group.received")?, 1);
    let locate = |msg: &Value| {
        lab.store.read(|db| {
            one(
                db,
                "SELECT j.task_id,m.goal_id,m.read_by FROM group_messages m
        JOIN jobs j ON j.id=m.target_job WHERE m.id=?",
                [field(msg, "id")],
            )
        })
    };
    let a = locate(&first)?;
    let b = locate(&second)?;
    assert_eq!(a["read_by"], original);
    assert_eq!(b["read_by"], "");
    for rev in 1..=2 {
        lab.store.write(|db| {
            e0d::control::apply(
                db,
                &lab.store.root,
                &json!({"id":a["goal_id"],"action":"goal",
            "rev":rev,"text":format!("第{rev}次重判")}),
            )
        })?;
        let successor = lab.next_job(field(&a, "task_id"))?;
        let pending = lab.next_job(field(&b, "task_id"))?;
        let recovered = lab.start(&successor)?;
        assert!(recovered.contains("原始复现条件甲"));
        assert!(!recovered.contains("原始复现条件乙"));
        assert!(lab.start(&pending)?.contains("原始复现条件乙"));
        assert_eq!(locate(&first)?["read_by"], original);
        if rev == 1 {
            assert_eq!(locate(&second)?["read_by"], pending);
        }
        assert_eq!(lab.count("group.received")?, 2);
        assert_eq!(lab.count("group.message")?, 2);
        assert_eq!(lab.count("board.read")?, 0);
    }
    Ok(())
}
impl Lab {
    fn receive(&self, request: &Value) -> Result<String> {
        let job = field(request, "job_id");
        self.start(job)?;
        let claim = self.call(
            job,
            "e0_task_claim",
            json!({"delegation":request["id"],"rev":request["rev"]}),
        )?;
        if claim["end_turn"] == true {
            self.finish(job)?;
            let next = self.store.read(|db| {
                one(
                    db,
                    "SELECT id FROM jobs WHERE task_id=? AND kind='work_resume'",
                    [field(request, "target_task")],
                )
            })?;
            let key = field(&next, "id");
            self.start(key)?;
            return Ok(key.into());
        }
        Ok(job.to_owned())
    }
}

#[test]
fn unread_assignment_cannot_be_retrieved_from_a_different_job_after_access_is_revoked() -> Result<()>
{
    let lab = Lab::new()?;
    let owner = lab.group("接手群")?;
    let receiver = lab.group("待收件群")?;
    let work = lab.work(&[&owner, &receiver])?;
    let claim = lab.accept(&work, &owner)?;
    let items = lab.plan(&["接手", "检验历史", "校验撤权"])?;
    let sender = &lab.assigned(&owner, &items[0])?;
    let send = |text: &str, item: &Value| {
        lab.call(
            sender,
            "e0_task_delegate",
            json!({"item_id":item,"dependencies":[claim["task"]],"group":receiver,"rev":1,"text":text}),
        )
    };
    let earlier = send("已接收的历史条件", &items[1])?;
    let prior_job = lab.receive(&earlier)?;
    lab.finish(&prior_job)?;
    let secret = "尚未交付的限阅条件";
    let pending = send(secret, &items[2])?;
    let grant = |enabled: bool| {
        lab.store.write(|db| {
            db.execute(
                "UPDATE groups SET scope=json_set(scope,'$.board_read',json(?)) WHERE id=?",
                params![enabled.to_string(), receiver],
            )?;
            Ok(())
        })
    };
    grant(false)?;
    let pending_job = field(&pending, "job_id");
    let rejected = lab.start(pending_job).unwrap_err();
    assert!(rejected.to_string().contains("可见范围"));
    let other = lab.contact(&receiver)?;
    let lookup = json!({"kind":"handoff","id":pending["message_id"]});
    let search = json!({"kind":"handoff","query":secret});
    let hits = lab.call(&other, "e0_record_search", search.clone())?;
    assert_eq!(
        hits["records"].as_array().unwrap().len(),
        0,
        "独立回合检索到未获准收取的原文"
    );
    assert!(lab.call(&other, "e0_record_read", lookup.clone()).is_err());
    assert!(field(&lab.call(sender, "e0_record_read", lookup.clone())?, "text").contains(secret));
    lab.finish(&other)?;
    grant(true)?;
    assert!(lab.start(pending_job)?.contains(secret));
    let restored = lab.call(pending_job, "e0_record_read", lookup)?;
    assert!(field(&restored, "text").contains(secret));
    assert_eq!(
        lab.call(pending_job, "e0_record_search", search)?["records"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let history = lab.call(
        pending_job,
        "e0_record_read",
        json!({"kind":"handoff","id":earlier["message_id"]}),
    )?;
    assert!(field(&history, "text").contains("已接收的历史条件"));
    Ok(())
}

#[test]
fn managing_a_group_does_not_grant_read_access_to_restricted_delegations() -> Result<()> {
    let lab = Lab::new()?;
    let origin = lab.group("任务发起者")?;
    let steward = lab.group("仅能管理该群")?;
    let manager = lab.contact(&steward)?;
    let worker = lab.create(&manager, "执行群", json!({}))?;
    let next = lab.group("获准的接收群")?;
    let work = lab.work(&[&origin, &worker, &next])?;
    let source = lab.accept(&work, &origin)?;
    let asset = lab.submit(&origin, field(&source, "job"))?;
    let instruction = "按仅向指定群提供的清单逐行复核";
    let items = lab.plan(&["发起复测", "按清单核对"])?;
    let request = lab.call(
        &lab.assigned(&origin,&items[0])?,
        "e0_task_delegate",
        json!({"item_id":items[1],"dependencies":[source["task"]],"group":worker,"text":instruction,"rev":1,"materials":[asset]}),
    )?;
    let owner = lab.receive(&request)?;
    let args = json!({"task":request["target_task"],"group":next,"mode":"transfer","reason":"移交复测","rev":1});
    let count = lab.count("group.message")?;
    assert!(
        lab.call(&manager, "e0_group_handoff", args.clone())
            .is_err()
    );
    assert_eq!(lab.count("group.message")?, count);
    let outgoing = lab.call(&owner, "e0_group_handoff", args)?;
    let context = lab.start(field(&outgoing, "job_id"))?;
    assert!(context.contains(instruction));
    assert!(context.contains(&asset));
    assert!(
        lab.call(
            &manager,
            "e0_record_read",
            json!({"kind":"handoff","id":outgoing["message_id"]})
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn delegated_work_preserves_the_original_audience_across_groups() -> Result<()> {
    let lab = Lab::new()?;
    let a = lab.group("接手方")?;
    let b = lab.group("派生任务执行方")?;
    let c = lab.group("未获准群")?;
    let d = lab.group("获准接收群")?;
    let work = lab.work(&[&a, &b, &d])?;
    let claim = lab.accept(&work, &a)?;
    let items = lab.plan(&["接手", "复测", "转交", "核对边界"])?;
    let delegated = lab.call(
        &lab.assigned(&a,&items[0])?,
        "e0_task_delegate",
        json!({"item_id":items[1],"dependencies":[claim["task"]],"group":b,"rev":1,"text":"单独复测"}),
    )?;
    let job = lab.receive(&delegated)?;
    let before = lab.count("group.message")?;
    assert!(
        lab.call(
            &job,
            "e0_task_delegate",
            json!({"group":c,"rev":1,"item_id":items[2],"text":"再委派"})
        )
        .is_err()
    );
    assert!(lab.call(&lab.core,"e0_group_handoff",json!({"task":delegated["target_task"],"group":c,"rev":1,"mode":"transfer","reason":"交接前核对"})).is_err());
    assert_eq!(before, lab.count("group.message")?);
    let onward = lab.call(
        &job,
        "e0_task_delegate",
        json!({"group":d,"rev":1,"item_id":items[2],"text":"在原范围内协作"}),
    )?;
    let final_job = lab.receive(&onward)?;
    assert!(
        lab.call(
            &final_job,
            "e0_task_delegate",
            json!({"group":c,"rev":1,"item_id":items[3],"text":"再次尝试"})
        )
        .is_err()
    );
    Ok(())
}
#[test]
fn mixed_sources_constrain_references_messages_and_materials_after_handoff() -> Result<()> {
    let lab = Lab::new()?;
    let a = lab.group("接手两份材料")?;
    let b = lab.group("交叉核查")?;
    let c = lab.group("只读第一份")?;
    let d = lab.group("两份均获准")?;
    let e = lab.group("只读第二份")?;
    let first = lab.work(&[&a, &b, &c, &d])?;
    let x = lab.accept(&first, &a)?;
    let second = lab.work(&[&a, &b, &d, &e])?;
    let y = lab.accept(&second, &a)?;
    let input = lab.submit(&a, field(&y, "job"))?;
    let items = lab.plan(&["交叉核查", "同时核查", "独立处理", "核查交接"])?;
    let request = lab.call(
        &lab.assigned(&a,&items[0])?,
        "e0_task_delegate",
        json!({"item_id":items[1],"dependencies":[x["task"]],"group":b,"rev":1,"text":"同时核查第二份成果","materials":[input]}),
    )?;
    let job = lab.receive(&request)?;
    let independent = lab.assigned(&b, &items[2])?;
    let output = lab.submit(&b, &job)?;
    let proof = lab.verify(&job, &output, "supported")?;
    let memory =
        json!({"topic":"交叉核查","scope":"两份材料","text":"复现通过","verification":proof["id"]});
    let dependent = lab.call(
        &independent,
        "e0_task_create",
        json!({"title":"依赖原结果","reason":"后续采用","dependencies":[request["target_task"]]}),
    )?;
    let references = json!([
        {"kind":"event","id":proof["id"]},
        {"kind":"task","id":request["target_task"]},
        {"kind":"artifact","id":output},
        {"kind":"task","id":dependent["id"]}
    ]);
    let outgoing = lab.count("group.message")?;
    for group in [&c, &e] {
        assert!(
            lab.call(
                &job,
                "e0_task_delegate",
                json!({"group":group,"rev":1,"item_id":items[3],"text":"越过来源范围"})
            )
            .is_err()
        );
        assert!(
            lab.call(
                &job,
                "e0_group_message",
                json!({"group":group,"text":"转达结果"})
            )
            .is_err()
        );
        assert!(
            lab.call(
                &job,
                "e0_board_post",
                json!({"type":"help","text":"扩大范围","groups":[group]})
            )
            .is_err()
        );
        assert!(
            lab.call(
                &independent,
                "e0_task_delegate",
                json!({"group":group,"rev":1,"item_id":items[3],"text":"转交材料","materials":[output]})
            )
            .is_err()
        );
        let delegate = json!({"group":group,"rev":1,"item_id":items[3],"text":"依赖该任务","dependencies":[request["target_task"]]});
        assert!(
            lab.call(&independent, "e0_task_delegate", delegate)
                .is_err()
        );
        for reference in references.as_array().unwrap() {
            assert!(
                lab.call(
                    &independent,
                    "e0_board_post",
                    json!({"type":"result","text":"引用结果","refs":[reference],"groups":[group]})
                )
                .is_err()
            );
        }
        let mut widened = memory.clone();
        widened["groups"] = json!([group]);
        assert!(lab.call(&independent, "e0_memory_write", widened).is_err());
    }
    assert_eq!(outgoing, lab.count("group.message")?);
    // 同群同目标的独立任务没有引用这一工作时，仍然可以正常交流。
    lab.call(
        &independent,
        "e0_group_message",
        json!({"group":c,"text":"无关事项"}),
    )?;
    let report = lab.call(
        &job,
        "e0_board_post",
        json!({"type":"discovery","text":"交集内的结论","refs":references}),
    )?;
    let entry = lab.call(&independent, "e0_memory_write", memory)?;
    let reader = lab.contact(&d)?;
    lab.call(&reader, "e0_board_read", json!({"post":report["id"]}))?;
    lab.call(&reader, "e0_memory_read", json!({"id":entry["id"]}))?;
    for group in [&c, &e] {
        let outsider = lab.contact(group)?;
        assert!(
            lab.call(&outsider, "e0_board_read", json!({"post":report["id"]}))
                .is_err()
        );
        assert!(
            lab.call(&outsider, "e0_memory_read", json!({"id":entry["id"]}))
                .is_err()
        );
        assert!(
            lab.call(
                &reader,
                "e0_board_post",
                json!({"source_id":report["id"],"groups":[group]})
            )
            .is_err()
        );
    }
    lab.call(
        &reader,
        "e0_board_post",
        json!({"source_id":report["id"],"groups":[a]}),
    )?;
    let accepted = lab.call(&lab.core,"e0_group_handoff",json!({"task":request["target_task"],"group":d,"rev":1,"mode":"transfer","reason":"获准的交接"}))?;
    let successor = lab.receive(&accepted)?;
    // 普通委派已改指新群。旧成果仍受最初传入的第二份材料约束，接手后的新工作也一样。
    for group in [&c, &e] {
        for reference in references.as_array().unwrap() {
            let post =
                json!({"type":"result","text":"交接前的材料","refs":[reference],"groups":[group]});
            assert!(lab.call(&independent, "e0_board_post", post).is_err());
        }
        assert!(
            lab.call(
                &successor,
                "e0_task_delegate",
                json!({"group":group,"rev":1,"item_id":items[3],"text":"交接后继续转交"})
            )
            .is_err()
        );
    }
    let post = json!({"type":"result","text":"保留有权的引用","refs":references,"groups":[d]});
    lab.call(&independent, "e0_board_post", post)?;
    Ok(())
}
#[test]
fn releasing_a_delegate_keeps_unrelated_files_and_checks_the_released_source() -> Result<()> {
    let lab = Lab::new()?;
    let steward = lab.group("托管群")?;
    let parent = lab.contact(&steward)?;
    let contributor = lab.create(&parent, "协作群", json!({}))?;
    let owner = lab.group("受限接手群")?;
    let work = lab.work(&[&owner, &contributor])?;
    let claim = lab.accept(&work, &owner)?;
    // 处理通知，不接手。该群随后仅以普通委派参与。
    let inbox = notice(&work, &contributor);
    lab.start(&inbox)?;
    lab.finish(&inbox)?;
    let items = lab.plan(&["处理受限材料", "复测材料"])?;
    let request = lab.call(
        &lab.assigned(&owner,&items[0])?,
        "e0_task_delegate",
        json!({"item_id":items[1],"dependencies":[claim["task"]],"group":contributor,"rev":1,"text":"给出复测结果"}),
    )?;
    let restricted = lab.receive(&request)?;
    let independent = lab.contact(&contributor)?;
    let mut outputs = Vec::new();
    for job in [&restricted, &independent] {
        outputs.push(lab.submit(&contributor, job)?);
        lab.finish(job)?;
    }
    lab.call(
        &parent,
        "e0_group_release",
        json!({"group":contributor,"reason":"协作结束","tools":outputs}),
    )?;
    let tasks = lab.store.read(|db| {
        query(
            db,
            "SELECT * FROM tasks WHERE group_id=? AND public=0",
            [&contributor],
        )
    })?;
    for task in tasks {
        e0d::environment::cleanup(&lab.store, &task)?;
    }
    lab.store.write(ensemble::settle)?;
    lab.store.write(|db| {
        let note=one(db,"SELECT text FROM handoffs WHERE sender=? AND kind='group_retention'", [&contributor])?;
        let body:Value=serde_json::from_str(field(&note,"text"))?;
        assert_eq!(body["artifacts"].as_array().unwrap().len(),1);
        assert_eq!(body["artifacts"][0]["artifact"], outputs[1]);
        assert_eq!(body["artifacts"][0]["tool"], true);
        assert!(!field(&note,"text").contains(&outputs[0]));
        let release=one(db,"SELECT data FROM events WHERE group_id=? AND kind='group.retained'", [&contributor])?;
        let data:Value=serde_json::from_str(field(&release,"data"))?;
        assert_eq!(data["restricted"][0]["artifact"],outputs[0]);
        // 物理释放由运行时测试覆盖。这里切换到释放后，按原群身份重新核查只读挂载。
        assert_eq!(db.execute("UPDATE group_lifecycle SET stage='released' WHERE group_id=? AND stage='releasing'",[&contributor])?,1);
        db.execute("UPDATE groups SET status='released' WHERE id=?",[&contributor])?;
        let task=field(&request,"target_task");
        assert!(ensemble::check_transfer(db, task, &contributor, &steward).is_err());
        ensemble::check_transfer(db, task, &contributor, &owner)?;
        let unrelated=one(db,"SELECT task_id FROM artifacts WHERE id=?",[&outputs[1]])?;
        ensemble::check_transfer(db,field(&unrelated,"task_id"),&contributor,&steward)?;
        Ok(())
    })
}

// 只在调试构建使用本机 App Server 替身。检查后台实际提交的只读范围和交接正文。
#[cfg(debug_assertions)]
fn dispatch_replies(lab: &Lab) -> Result<Vec<Value>> {
    use std::{
        path::Path,
        process::{Child, Stdio},
        thread,
        time::{Duration, Instant},
    };
    struct Host(Child);
    impl Drop for Host {
        fn drop(&mut self) {
            if self.0.try_wait().ok().flatten().is_none() {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
    }
    let home = tempfile::tempdir()?;
    let base = home.path().canonicalize()?;
    fs::create_dir(base.join("account"))?;
    fs::write(
        base.join("read.cjs"),
        r#"
const {createHash} = require('node:crypto')
const path = require('node:path')
const assert = require('node:assert/strict')
const reads = new Map()
let policy
exports.handle = ({request:{method,params:p,id,result},complete}) => {
  if (method==='thread/start'||method==='thread/resume') policy=p.fixtureSandbox.filesystem
  const file=reads.get(id)
  if (!file) return
  const value=result.contentItems[0].text
  assert.equal(result.success,true,value)
  const read=JSON.parse(value)
  assert.equal(read.path,file.path)
  // 两份原件都以文件名作为全文。
  assert.equal(read.text,file.name)
  assert.equal(createHash('sha256').update(read.text).digest('hex'),file.hash)
  reads.delete(id)
  if (!reads.size) complete('原件与摘要一致')
  return true
}
exports.turn = ({p,send,session,turn}) => {
  const line=p.input[0].text.split('\n').find(s=>s.startsWith('[{')&&s.includes('"expected":'))
  if (!line) return false
  for (const file of JSON.parse(line)) {
    const dir=path.join(process.env.E0_FIXTURE_ROOT,'artifacts',file.id)
    assert.equal(path.dirname(file.path),dir)
    assert.equal(policy[dir],'read')
    reads.set(file.id,file)
    send({method:'item/tool/call',id:file.id,params:{
      threadId:session,turnId:turn,callId:file.id,tool:'e0_read',arguments:{path:file.path}
    }})
  }
  return true
}
"#,
    )?;
    let service = |cmd: &str| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_e0d"));
        c.arg(cmd)
            .arg("--data")
            .arg(&lab.store.root)
            .current_dir(&base)
            .env_clear()
            .env("HOME", &base)
            .env("TMPDIR", &base)
            .env("PATH", "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin")
            .env("CODEX_HOME", base.join("account"))
            .env(
                "E0_CODEX_BIN",
                Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/codex.cjs"),
            )
            .env("E0_FIXTURE_LOG", base.join("calls"))
            .env("E0_FIXTURE_ROOT", &lab.store.root)
            .env("E0_FIXTURE_MODULE", base.join("read.cjs"))
            .stdin(Stdio::null());
        c
    };
    let mut host = Host(service("serve").spawn()?);
    let started = Instant::now();
    loop {
        anyhow::ensure!(
            started.elapsed() < Duration::from_secs(45) && host.0.try_wait()?.is_none(),
            "隔离消息板投递未结束"
        );
        if lab.store.read(|db| {
            Ok(db.query_row(
            "SELECT NOT EXISTS(SELECT 1 FROM jobs WHERE state IN('claimed','queued','running'))",
            [], |r| r.get::<_,bool>(0))?)
        })? {
            break;
        }
        thread::sleep(Duration::from_millis(60));
    }
    assert!(service("shutdown").output()?.status.success());
    assert!(host.0.wait()?.success());
    fs::read_to_string(base.join("calls"))
        .unwrap_or_default()
        .lines()
        .map(|line| Ok(serde_json::from_str(line)?))
        .collect()
}

#[test]
#[cfg(debug_assertions)]
fn reply_archive_reaches_only_the_receiving_turn_and_its_verifier() -> Result<()> {
    let lab = Lab::new()?;
    let a = lab.group("提交方")?;
    let b = lab.group("并行接手方")?;
    let c = lab.group("中途失去读取权限")?;
    let d = lab.group("申请独立复核")?;
    let work = lab.work(&[&a, &b, &c, &d])?;
    let first = lab.accept(&work, &a)?;
    let second = lab.accept(&work, &b)?;
    let third = lab.accept(&work, &c)?;
    let fourth = lab.accept(&work, &d)?;
    let job = field(&first, "job");
    let root = &lab.store.root;
    let write = |name: &str| {
        fs::write(root.join("work").join(&a).join(name), name)?;
        lab.store
            .write(|db| e0d::environment::artifact(db, root, job, name, name))
    };
    let submitted = write("原件.txt")?;
    let input = write("依据.txt")?;
    let private = write("未分享.txt")?;
    let reply = lab.call(
        job,
        "e0_board_reply",
        json!({"post":work["id"],"text":"复现结果",
        "artifact":submitted,"refs":[{"kind":"artifact","id":input}]}),
    )?;
    let core = notice(&reply, "core");
    let peer = notice(&reply, &b);
    let removed = notice(&reply, &c);
    let unrelated = lab.call(
        &lab.core,
        "e0_group_message",
        json!({"group":b,"text":"同一群另一项独立工作"}),
    )?;
    lab.finish(job)?;
    lab.finish(field(&second, "job"))?;
    lab.finish(field(&third, "job"))?;
    lab.finish(field(&fourth, "job"))?;
    let receiving = notice(&reply, &d);
    lab.start(&receiving)?;
    let request = lab.call(
        &receiving,
        "e0_verify_request",
        json!({"text":"在草稿区核对回复原件"}),
    )?;
    lab.finish(&receiving)?;
    lab.store.write(|db| {
        let attempt: String =
            db.query_row("SELECT attempt_id FROM jobs WHERE id=?", [&lab.core], |r| {
                r.get(0)
            })?;
        assert!(queue::returned(db, &lab.core, &attempt, "已发布")?);
        assert!(queue::delivered(db, &lab.core, &attempt)?);
        db.execute(
            "UPDATE groups SET scope=json_set(scope,'$.board_read',json('false')) WHERE id=?",
            [&c],
        )?;
        Ok(())
    })?;
    let calls = dispatch_replies(&lab)?;
    let artifacts = root.join("artifacts");
    let materials = |job: &str| {
        lab.store.read(|db|query(db,"SELECT j.state,j.result,j.member_id,e.data FROM jobs j LEFT JOIN events e
        ON e.task_id=j.task_id AND e.attempt_id=j.attempt_id AND e.kind='group.materials' WHERE j.id=?", [job]))
    };
    for target in [&core[..], &peer[..], field(&request, "job_id")] {
        let rows = materials(target)?;
        assert_eq!(rows[0]["state"], "done", "{rows:?}");
        let data = e0d::db::parsed(field(&rows[0], "data"));
        let mounts = data["materials"].as_array().context("未收到回复原件")?;
        assert_eq!(mounts.len(), 2);
        for (id, name) in [(&submitted, "原件.txt"), (&input, "依据.txt")] {
            let hash = e0d::db::sha(name);
            assert!(mounts.iter().any(|row| row["id"] == *id
                && row["source"] == reply["id"]
                && row["hash"] == hash));
            let read = lab.store.read(|db| {
                one(
                    db,
                    "SELECT json_extract(e.data,'$.item.path') path,json_extract(e.data,'$.item.hash') hash
                     FROM events e JOIN jobs j ON j.attempt_id=e.attempt_id
                     WHERE j.id=? AND e.kind='receipt' AND e.action_id=?
                       AND json_extract(e.data,'$.host_tool')='e0_read' AND json_extract(e.data,'$.stage')='completed'
                       AND json_extract(e.data,'$.item.type')='fileRead' AND json_extract(e.data,'$.item.status')='completed'",
                    params![target, id],
                )
            })?;
            assert_eq!(read["path"], json!(artifacts.join(id).join(name)));
            assert_eq!(read["hash"], hash);
        }
    }
    for target in [&removed[..], field(&unrelated, "target_job")] {
        let rows = materials(target)?;
        assert_eq!(rows[0]["state"], "done", "{rows:?}");
        assert!(rows[0]["data"].is_null());
    }
    let mut count = 0;
    for call in &calls {
        let p = &call["params"];
        if !matches!(field(call, "method"), "thread/start" | "thread/resume") {
            continue;
        }
        let fs = &p["fixtureSandbox"]["filesystem"];
        assert_eq!(fs[root.to_str().unwrap()], "deny");
        assert!(fs[artifacts.to_str().unwrap()].is_null());
        assert!(fs[artifacts.join(&private).to_str().unwrap()].is_null());
        let access = &fs[artifacts.join(&submitted).to_str().unwrap()];
        assert_eq!(access, &fs[artifacts.join(&input).to_str().unwrap()]);
        if !access.is_null() {
            assert_eq!(access, "read");
            count += 1;
        }
    }
    assert_eq!(count, lab.count("group.materials")?);
    assert_eq!(lab.count("board.read")?, 0);
    Ok(())
}

#[test]
fn reply_archive_must_be_a_single_unlinked_original_from_the_sender() -> Result<()> {
    use std::os::unix::fs::symlink;
    let lab = Lab::new()?;
    let group = lab.group("提交群")?;
    let work = lab.work(&[&group])?;
    let claim = lab.accept(&work, &group)?;
    let job = field(&claim, "job");
    let root = &lab.store.root;
    let workspace = root.join("work").join(&group);
    let host = root.join("内部记录");
    fs::write(&host, "本机内部材料")?;
    let submit = |path: &str| {
        lab.store
            .write(|db| e0d::environment::artifact(db, root, job, path, "结果"))
    };
    fs::hard_link(&host, workspace.join("硬链接"))?;
    symlink(&host, workspace.join("软链接"))?;
    for path in ["硬链接", "软链接", "../../内部记录", host.to_str().unwrap()] {
        assert!(submit(path).is_err(), "{path}");
    }
    assert_eq!(lab.count("artifact.created")?, 0);
    let source = workspace.join("结果");
    fs::write(&source, "独立成果")?;
    let key = submit("结果")?;
    let archive = root.join("artifacts").join(&key);
    let file = archive.join("结果");
    let publish = || {
        lab.call(
            job,
            "e0_board_reply",
            json!({"post":work["id"],"text":"回传独立成果","artifact":key}),
        )
    };
    fs::write(archive.join("夹带"), "私人内容")?;
    assert!(publish().is_err());
    fs::remove_file(archive.join("夹带"))?;
    let outside = root.join("同内容副本");
    fs::rename(&file, &outside)?;
    symlink(&outside, &file)?;
    assert!(publish().is_err());
    fs::remove_file(&file)?;
    fs::hard_link(&outside, &file)?;
    assert!(publish().is_err());
    fs::remove_file(&file)?;
    fs::rename(&outside, &file)?;
    // 即使可变索引的摘要与篡改后的文件相符，仍须匹配原始提交回执。
    fs::write(&file, "被替换的内容")?;
    lab.store.write(|db| {
        db.execute(
            "UPDATE artifacts SET hash=? WHERE id=?",
            params![e0d::db::sha("被替换的内容"), key],
        )?;
        Ok(())
    })?;
    assert!(publish().is_err());
    assert_eq!(lab.count("board.result")?, 0);
    Ok(())
}

#[test]
#[cfg(debug_assertions)]
fn reply_archive_is_rechecked_after_delivery_before_the_native_turn() -> Result<()> {
    for change_goal in [false, true] {
        let lab = Lab::new()?;
        let group = lab.group("产出者")?;
        let post = lab.work(&[&group])?;
        let claim = lab.accept(&post, &group)?;
        let job = field(&claim, "job");
        let root = &lab.store.root;
        fs::write(root.join("work").join(&group).join("原件"), "等待回传")?;
        let key = lab
            .store
            .write(|db| e0d::environment::artifact(db, root, job, "原件", "原件"))?;
        let answer = lab.call(
            job,
            "e0_board_reply",
            json!({"post":post["id"],"artifact":key,"text":"回传"}),
        )?;
        let target = notice(&answer, "core");
        lab.finish(job)?;
        let incoming = lab.store.write(|db| {
            let attempt: String =
                db.query_row("SELECT attempt_id FROM jobs WHERE id=?", [&lab.core], |r| {
                    r.get(0)
                })?;
            assert!(queue::returned(db, &lab.core, &attempt, "已发布")?);
            assert!(queue::delivered(db, &lab.core, &attempt)?);
            one(db, "SELECT task_id FROM jobs WHERE id=?", [&target])
        })?;
        let archive = root.join("artifacts").join(&key);
        let job = if change_goal {
            lab.change_goal(field(&post, "public_task"))?;
            lab.next_job(field(&incoming, "task_id"))?
        } else {
            // 仍有相同的内容和摘要，但文件已被链接到归档外。
            fs::hard_link(archive.join("原件"), root.join("额外链接"))?;
            target
        };
        let calls = dispatch_replies(&lab)?;
        let state = lab
            .store
            .read(|db| one(db, "SELECT state,result FROM jobs WHERE id=?", [&job]))?;
        if change_goal {
            assert_eq!(state["state"], "done", "{state}");
        } else {
            assert_eq!(state["state"], "failed", "{state}");
            assert!(field(&state, "result").contains("移交的材料与登记内容不符"));
        }
        assert_eq!(lab.count("group.materials")?, 0);
        assert!(
            calls
                .iter()
                .all(|call| !call.to_string().contains(archive.to_str().unwrap()))
        );
    }
    Ok(())
}

// 一条定向求助的回复可以来自独立任务。收件后依然不能把它转给未获准的群。
#[test]
fn reply_archive_cannot_expand_the_private_audience_or_cross_goals() -> Result<()> {
    let lab = Lab::new()?;
    let a = lab.group("受邀群")?;
    let b = lab.group("无关群")?;
    let post = lab.call(
        &lab.core,
        "e0_board_post",
        json!({"type":"help","groups":[a],"text":"指定群核对"}),
    )?;
    let independent = lab.contact(&a)?;
    let outsider = lab.contact(&b)?;
    let other_goal = lab.goal()?;
    let key = lab.submit(&a, &independent)?;
    let answer = lab.call(
        &independent,
        "e0_board_reply",
        json!({"post":post["id"],"text":"定向结果","artifact":key}),
    )?;
    let delivery = notice(&answer, "core");
    lab.start(&delivery)?;
    for actor in [&other_goal, &outsider] {
        assert!(
            lab.call(actor, "e0_board_read", json!({"post":answer["id"]}))
                .is_err()
        );
        assert!(
            lab.call(
                actor,
                "e0_board_post",
                json!({"type":"result","text":"引用无权成果","refs":[{"kind":"artifact","id":key}]})
            )
            .is_err()
        );
    }
    assert!(
        lab.call(
            &delivery,
            "e0_group_message",
            json!({"group":b,"text":"扩大读者范围"})
        )
        .is_err()
    );
    assert!(
        lab.call(
            &delivery,
            "e0_board_post",
            json!({"type":"result","text":"扩大读者范围","groups":[b]})
        )
        .is_err()
    );
    lab.call(
        &delivery,
        "e0_group_message",
        json!({"group":a,"text":"仍在指定群内交流"}),
    )?;
    Ok(())
}

#[test]
fn reconcile_unknown_effect_from_original_receipts_without_executing_again() -> Result<()> {
    let lab = Lab::new()?;
    let first = lab.group("失联组")?;
    let second = lab.group("接手组")?;
    let work = lab.work(&[&first, &second])?;
    let owner = lab.accept(&work, &first)?;
    let job = field(&owner, "job");
    let cases = [
        ("已生效", vec![true], "applied"),
        ("未生效", vec![false], "not_applied"),
        ("相互矛盾", vec![true, false], "unknown"),
        ("没有输出", vec![], "unknown"),
    ];
    let mut intents = Vec::new();
    for (purpose, results, expected) in cases {
        let args = json!({"public_task":work["public_task"],"purpose":purpose});
        let claim = lab.call(job, "e0_effect_claim", args.clone())?;
        let intent = field(&claim, "intent");
        for applied in results {
            lab.command(
                job,
                &format!(r#"printf '%s\n' '{{"intent":"{intent}","applied":{applied}}}'"#),
                "",
            )?;
        }
        intents.push((args, expected, intent.to_owned()));
    }
    lab.store
        .write(|db| queue::unknown(db, job, "原生进程已中断"))?;
    lab.store.write(queue::recover)?;
    assert_eq!(lab.count("effect.resolved")?, 2);
    let successor = lab.accept(&work, &second)?;
    for (args, expected, intent) in intents {
        let row = lab.store.read(|db| {
            one(
                db,
                "SELECT state,receipt FROM effect_intents WHERE id=?",
                [&intent],
            )
        })?;
        assert_eq!(row["state"], expected);
        assert_eq!(field(&row, "receipt").is_empty(), expected == "unknown");
        let inherited = lab.call(field(&successor, "job"), "e0_effect_claim", args)?;
        assert_eq!(inherited["execute"], expected == "not_applied");
    }
    Ok(())
}
