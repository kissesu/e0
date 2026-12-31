//! 用独立用户目录和真实 SQLite 事务校验群内接口，不连接供应商或正式数据。
#[path = "fixtures/approval.rs"]
mod approval;
use anyhow::Result;
use e0d::{
    control,
    db::{Store, event, field, now, one, query, sha},
    ensemble, environment, ingress,
};
use rusqlite::params;
use serde_json::{Value, json};
use std::{
    fs,
    sync::{Arc, Barrier},
    thread,
};
use tempfile::TempDir;

struct Lab {
    _dir: TempDir,
    store: Store,
}

impl Lab {
    fn new() -> Result<Self> {
        let dir = tempfile::tempdir()?;
        let store = Store::create(dir.path())?;
        store.write(|db| ensemble::init(db, &store.root))?;
        Ok(Self { _dir: dir, store })
    }
    fn task(&self, text: &str) -> Result<(String, String)> {
        self.store.write(|db| {
            let receipt = ingress::send(db, &json!({"text":text}))?;
            let task = field(&receipt, "task_id");
            let job: String =
                db.query_row("SELECT id FROM jobs WHERE task_id=?", [task], |r| r.get(0))?;
            db.execute("UPDATE tasks SET state='running' WHERE id=?", [task])?;
            db.execute("UPDATE jobs SET state='running' WHERE id=?", [&job])?;
            ensemble::capture(db, &self.store.root, task)?;
            Ok((task.to_owned(), job))
        })
    }
    fn start(&self, job: &str) -> Result<String> {
        self.store.write(|db| {
            db.execute(
                "UPDATE jobs SET state='running' WHERE id=? AND state='queued'",
                [job],
            )?;
            ensemble::context(db, job)
        })
    }
    fn finish(&self, job: &str, text: &str) -> Result<bool> {
        self.store.write(|db| {
            let visible = ensemble::finish(db, &self.store.root, job, text)?;
            db.execute(
                "UPDATE jobs SET state='done',result=? WHERE id=?",
                params![text, job],
            )?;
            Ok(visible)
        })
    }
    fn invoke(&self, job: &str, id: &str, tool: &str, args: Value) -> Result<Value> {
        ensemble::prepare_call(&self.store, job, id, tool, &args)?.run()
    }
    fn item(&self, job: &str) -> Result<Value> {
        let plan = self.invoke(
            job,
            "plan-work",
            "e0_work_start",
            json!({"project":"资料","items":["独立核对材料"]}),
        )?;
        Ok(plan["items"][0]["item_id"].clone())
    }
    fn config(&self, member: &str) -> Result<Value> {
        self.store
            .write(|db| ensemble::read_config(db, &self.store.root, member))
    }
    fn save(&self, member: &str, rev: &str, text: &str) -> Result<Value> {
        self.store
            .write(|db| ensemble::save_config(db, &self.store.root, member, rev, text))
    }
    fn append(&self, member: &str, added: &str) -> Result<Value> {
        let base = self.config(member)?;
        self.save(
            member,
            field(&base, "rev"),
            &format!("{}\n{added}\n", base["text"].as_str().unwrap()),
        )
    }
}

#[test]
fn identities_capabilities_and_role_checks_share_one_definition() -> Result<()> {
    let lab = Lab::new()?;
    lab.store.write(|db| ensemble::init(db, &lab.store.root))?;
    let members = lab.store.read(|db| {
        query(
            db,
            "SELECT id,role,name,checks FROM members WHERE group_id='core' ORDER BY rowid",
            [],
        )
    })?;
    assert_eq!(
        members.iter().map(|m| field(m, "id")).collect::<Vec<_>>(),
        ["co-1", "re-1", "en-1", "ve-1", "ch-1", "ch-2", "ch-3"]
    );
    assert_eq!(
        members
            .iter()
            .filter(|m| m["role"] == "ch")
            .map(|m| field(m, "checks"))
            .collect::<Vec<_>>(),
        ["co-1", "re-1", "en-1"]
    );
    lab.store.write(|db| {
        control::apply(
            db,
            &lab.store.root,
            &json!({"action":"profile","id":"human","name":"清禾"}),
        )
    })?;
    let shared = lab.config("")?;
    assert!(field(&shared, "text").contains("{{称呼}}"));
    let expand = |config: &Value| field(config, "text").replace("{{称呼}}", "清禾");
    let shared = expand(&shared);
    for member in members {
        let key = field(&member, "id");
        let config = lab.config(key)?;
        let text = expand(&config);
        assert_eq!(
            text.lines()
                .filter(|l| l.starts_with("## "))
                .collect::<Vec<_>>(),
            ["## 角色", "## 能力", "## 职责", "## 规范"]
        );
        let specs = lab.store.read(|db| ensemble::tools(db, key))?;
        assert!(!specs.is_empty());
        for t in specs {
            let desc = field(&t, "description");
            assert!(!desc.contains("{{称呼}}"));
            assert!(
                text.contains(desc) || shared.contains(desc),
                "{key} 的能力和工具说明不一致，{desc}"
            );
            assert_eq!(t["inputSchema"]["additionalProperties"], false);
            if member["role"] != "co" {
                assert_ne!(t["name"], "e0_member_add");
            }
            if matches!(field(&member, "role"), "ch" | "ve") {
                assert_ne!(t["name"], "e0_result_submit");
            }
        }
    }
    let (_, job) = lab.task("核对本群角色")?;
    assert!(
        lab.invoke(&job, "01", "e0_member_add", json!({"role":"co"}))
            .is_err()
    );
    assert!(
        lab.invoke(
            &job,
            "02",
            "e0_task_delegate",
            json!({"member":"en-1","item_id":lab.item(&job)?,"text":"指派","actor":"co-1"})
        )
        .is_err()
    );
    assert!(
        lab.invoke(
            &job,
            "03",
            "e0_task_delegate",
            json!({"member":"ve-1","item_id":lab.item(&job)?,"text":"实现"})
        )
        .is_err()
    );
    assert!(
        lab.invoke(
            &job,
            "04",
            "e0_member_state",
            json!({"member":"co-1","status":"disabled","reason":"替换"})
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn concurrent_editors_keep_the_losing_draft_and_the_disk_revision() -> Result<()> {
    let lab = Lab::new()?;
    let config = lab.config("re-1")?;
    let barrier = Arc::new(Barrier::new(2));
    let writes = ["先核对来源", "先核对时间"].map(|marker| {
        let store = lab.store.clone();
        let body = format!("{}\n{marker}", field(&config, "text"));
        let rev = field(&config, "rev").to_owned();
        let barrier = barrier.clone();
        thread::spawn(move || {
            barrier.wait();
            store.write(|db| ensemble::save_config(db, &store.root, "re-1", &rev, &body))
        })
    });
    let results = writes
        .into_iter()
        .map(|handle| handle.join().unwrap())
        .collect::<Result<Vec<_>>>()?;
    assert_eq!(results.iter().filter(|r| r["conflict"] == true).count(), 1);
    let current = lab.config("re-1")?;
    assert_ne!(current["text"], current["draft"]);
    assert_eq!(current["base_rev"], config["rev"]);
    let path = lab.store.root.join("groups/core/members/re-1/AGENT.md");
    let external = format!("{}\n外部修订", field(&current, "text"));
    fs::write(&path, &external)?;
    let stale = lab.save("re-1", field(&current, "rev"), field(&current, "draft"))?;
    assert_eq!(stale["conflict"], true);
    assert_eq!(stale["text"], external);
    assert_eq!(fs::read_to_string(&path)?, external);
    assert!(lab.save("re-1", field(&stale, "rev"), " ").is_err());
    assert!(
        lab.save(
            "re-1",
            field(&stale, "rev"),
            &format!("{external}\napi_key=never-store-this")
        )
        .is_err()
    );
    assert!(lab.config("../re-1").is_err());
    Ok(())
}

#[test]
fn missing_group_config_recovers_and_rejects_indirection() -> Result<()> {
    let lab = Lab::new()?;
    let file = lab.store.root.join("groups/core/GROUP.md");
    fs::remove_file(&file)?;
    let missing = lab.config("")?;
    assert!(missing["error"].is_string());
    let restored = lab.save("", field(&missing, "rev"), field(&missing, "default_text"))?;
    assert_eq!(restored["text"], missing["default_text"]);
    fs::remove_file(&file)?;
    let other = lab.store.root.join("外部文件");
    fs::write(&other, "保持原样")?;
    std::os::unix::fs::symlink(&other, &file)?;
    assert!(lab.config("")?["error"].is_string());
    assert!(
        lab.save("", field(&restored, "rev"), field(&restored, "text"))
            .is_err()
    );
    assert_eq!(fs::read_to_string(&other)?, "保持原样");
    Ok(())
}

#[test]
fn snapshots_are_per_work_and_context_is_private() -> Result<()> {
    let lab = Lab::new()?;
    lab.append("", "共同规范甲")?;
    lab.append("co-1", "协调者私有甲")?;
    lab.append("re-1", "研究者私有甲")?;
    lab.append("en-1", "工程师私有甲")?;
    let (task, co) = lab.task("核对快照")?;
    lab.append("", "共同规范乙")?;
    lab.append("re-1", "研究者私有乙")?;
    lab.store
        .write(|db| ensemble::capture(db, &lab.store.root, &task))?;
    let context = lab.start(&co)?;
    assert!(context.contains("共同规范甲") && context.contains("协调者私有甲"));
    assert!(!context.contains("共同规范乙") && !context.contains("研究者私有甲"));
    let delegated = lab.invoke(
        &co,
        "d",
        "e0_task_delegate",
        json!({"member":"re-1","item_id":lab.item(&co)?,"text":"独立调研"}),
    )?;
    let re = field(&delegated, "job_id");
    let ctx = lab.start(re)?;
    assert!(ctx.contains("研究者私有甲") && ctx.contains("共同规范甲") && ctx.contains("独立调研"));
    assert!(
        !ctx.contains("协调者私有甲")
            && !ctx.contains("研究者私有乙")
            && !ctx.contains("工程师私有甲")
    );
    assert!(
        lab.invoke(re, "wrong", "e0_member_add", json!({"role":"en"}))
            .is_err()
    );
    assert!(!lab.finish(&co, "内部委派")?);
    assert!(!lab.finish(re, "这是研究结果")?);
    let (_, next) = lab.task("继续")?;
    let next_context = lab.start(&next)?;
    assert!(next_context.contains("共同规范乙") && next_context.contains("这是研究结果"));
    let again = lab.invoke(
        &next,
        "d",
        "e0_task_delegate",
        json!({"member":"re-1","item_id":lab.item(&next)?,"text":"继续调研"}),
    )?;
    assert!(lab.start(field(&again, "job_id"))?.contains("研究者私有乙"));
    Ok(())
}

#[test]
fn new_member_uses_creation_revision_and_never_inherits_a_session() -> Result<()> {
    let lab = Lab::new()?;
    let (_, co) = lab.task("需要并行实现")?;
    let (_, other) = lab.task("另一项工作")?;
    let add = json!({"role":"en","name":"图形工程师"});
    let new = lab.invoke(&co, "n", "e0_member_add", add.clone())?;
    assert_eq!(lab.invoke(&co, "n", "e0_member_add", add)?, new);
    assert!(
        lab.invoke(&co, "n", "e0_member_add", json!({"role":"ve"}))
            .is_err()
    );
    assert_eq!(new["id"], "en-2");
    assert_eq!(new["checker"], "ch-4");
    lab.append("en-2", "创建后才加入的规则")?;
    for sender in [&co, &other] {
        let d = lab.invoke(
            sender,
            "d",
            "e0_task_delegate",
            json!({"member":"en-2","item_id":lab.item(sender)?,"text":"查找复现条件"}),
        )?;
        let ctx = lab.start(field(&d, "job_id"))?;
        assert!(ctx.contains("图形工程师") && !ctx.contains("创建后才加入的规则"));
    }
    for state in ["paused", "active", "disabled"] {
        lab.invoke(
            &co,
            state,
            "e0_member_state",
            json!({"member":"en-2","status":state,"reason":"按工作调整"}),
        )?;
        assert_eq!(
            lab.store.read(|db| ensemble::tools(db, "en-2")).is_ok(),
            state == "active"
        );
    }
    assert!(lab.store.read(|db| ensemble::tools(db, "ch-4")).is_err());
    assert!(
        lab.invoke(
            &co,
            "reactivate",
            "e0_member_state",
            json!({"member":"en-2","status":"active","reason":"不应复活"})
        )
        .is_err()
    );
    let next = lab.invoke(&co, "replace", "e0_member_add", json!({"role":"en"}))?;
    assert_eq!(next["id"], "en-3");
    assert_eq!(
        lab.store.read(|db| one(
            db,
            "SELECT COUNT(*) AS n FROM sessions WHERE member_id='en-3'",
            []
        ))?["n"],
        0
    );
    Ok(())
}

#[test]
fn only_explicit_checks_reach_the_paired_checker_and_return_to_sender() -> Result<()> {
    let lab = Lab::new()?;
    for (member, checker) in [("co-1", "ch-1"), ("re-1", "ch-2"), ("en-1", "ch-3")] {
        let (task, co) = lab.task("核对计划")?;
        let sender = if member == "co-1" {
            co.clone()
        } else {
            let d = lab.invoke(
                &co,
                "dispatch",
                "e0_task_delegate",
                json!({"member":member,"item_id":lab.item(&co)?,"text":"提出计划"}),
            )?;
            let job = field(&d, "job_id");
            lab.start(job)?;
            job.to_owned()
        };
        let plan = lab.invoke(
            &sender,
            "plan",
            "e0_plan_submit",
            json!({"text":"先重现实验"}),
        )?;
        let checks = || {
            lab.store.read(|db| {
                Ok(db.query_row(
                    "SELECT count(*) FROM jobs j JOIN members m ON m.id=j.member_id
                     WHERE j.task_id=? AND m.role='ch'",
                    [&task],
                    |r| r.get::<_, i64>(0),
                )?)
            })
        };
        assert!(plan.get("review").is_none());
        assert_eq!(checks()?, 0);
        let explicit = lab.invoke(
            &sender,
            "draft",
            "e0_check_request",
            json!({"text":"草案交接"}),
        )?;
        assert_eq!(explicit["recipient"], checker);
        let check = field(&explicit, "job_id");
        assert!(lab.start(check)?.contains("草案交接"));
        assert!(
            lab.invoke(
                check,
                "wrong",
                "e0_result_submit",
                json!({"text":"伪造结论","evidence":"无"})
            )
            .is_err()
        );
        assert!(!lab.finish(&sender, "请先检查")?);
        assert!(!lab.finish(check, "补充反向用例")?);
        let feedback = lab.store.read(|db| {
            one(
                db,
                "SELECT id,member_id FROM jobs WHERE task_id=? AND kind='feedback'",
                [&task],
            )
        })?;
        assert_eq!(feedback["member_id"], member);
        let next = field(&feedback, "id");
        let context = lab.start(next)?;
        assert!(context.contains("补充反向用例"));
        assert!(context.contains("改动大、涉及数据、权限或不可撤回的操作时请检查者或验证者复核，小而容易撤回的改动可以直接交付。"));
        let declared = lab.invoke(
            next,
            "complete",
            "e0_result_submit",
            json!({"text":"已执行","evidence":"命令已退出"}),
        )?;
        assert!(declared.get("review").is_none());
        assert_eq!(checks()?, 1);
        assert_eq!(lab.finish(next, "已执行")?, member == "co-1");
    }
    Ok(())
}

#[test]
fn correction_and_stop_cannot_publish_a_late_answer() -> Result<()> {
    let lab = Lab::new()?;
    let (task, co) = lab.task("确认旧判断")?;
    lab.invoke(&co, "plan", "e0_plan_submit", json!({"text":"认为已完成"}))?;
    let request = lab.invoke(&co, "check", "e0_check_request", json!({"text":"核对计划"}))?;
    let review = field(&request, "job_id");
    lab.start(review)?;
    lab.invoke(
        review,
        "repair",
        "e0_correction",
        json!({"text":"缺少复测","evidence":"原失败条件未跑"}),
    )?;
    assert!(!lab.finish(review, "仍需继续")?);
    let feedback = lab.store.read(|db| {
        one(
            db,
            "SELECT id FROM jobs WHERE task_id=? AND kind='feedback'",
            [&task],
        )
    })?;
    let job = field(&feedback, "id");
    assert!(lab.start(job)?.contains("原失败条件未跑"));
    lab.store.write(|db| control::stop(db, &task, "停止"))?;
    assert!(
        lab.invoke(
            job,
            "late",
            "e0_timer_create",
            json!({"text":"迟到任务","due_at":now()+10000})
        )
        .is_err()
    );
    assert!(lab.finish(job, "已完成").is_err());
    assert!(
        lab.store
            .read(|db| query(db, "SELECT * FROM follows", []))?
            .is_empty()
    );
    Ok(())
}

#[test]
fn searchable_originals_exclude_private_transcripts_unrelated_receipts_and_summaries() -> Result<()>
{
    let lab = Lab::new()?;
    let (task, co) = lab.task("原话甲，不改写")?;
    let (other, _) = lab.task("另一条消息")?;
    let delegated = lab.invoke(
        &co,
        "delegate",
        "e0_task_delegate",
        json!({"member":"re-1","item_id":lab.item(&co)?,"text":"核对资料"}),
    )?;
    let re = field(&delegated, "job_id");
    lab.start(re)?;
    let private = lab.invoke(
        &co,
        "private",
        "e0_member_message",
        json!({"member":"en-1","text":"其他成员专属资料"}),
    )?;
    let mine = lab.invoke(
        &co,
        "mine",
        "e0_member_message",
        json!({"member":"re-1","text":"收到的资料"}),
    )?;
    let (command,summary,unrelated,private_call,original)=lab.store.write(|db|{
        let command=json!({"item":{"type":"commandExecution","command":"打印证据","cwd":"本群","exitCode":0,"aggregatedOutput":"测试输出"}});
        let ok=event(db,"receipt",&task,"en-1",command.clone())?;
        let summary=event(db,"receipt",&task,"en-1",json!({"item":{"type":"reasoning","summary":["其他成员的推理摘要"]}}))?;
        let unrelated=event(db,"receipt",&other,"co-1",command)?;
        let private_call=event(db,"receipt",&task,"en-1",json!({"item":{"type":"dynamicToolCall","tool":"e0_record_read","result":"其他成员专属资料"}}))?;
        let original:String=db.query_row("SELECT source FROM tasks WHERE id=?",[&task],|r|r.get(0))?;
        Ok((ok,summary,unrelated,private_call,original))
    })?;
    for (kind, key) in [
        ("receipt", summary.as_str()),
        ("receipt", unrelated.as_str()),
        ("receipt", private_call.as_str()),
        ("handoff", field(&private, "id")),
    ] {
        assert!(
            lab.invoke(re, key, "e0_record_read", json!({"kind":kind,"id":key}))
                .is_err()
        );
    }
    let found = lab.invoke(re, "find", "e0_record_search", json!({"query":"资料"}))?;
    assert!(!found.to_string().contains("其他成员专属资料"));
    assert!(found.to_string().contains("收到的资料"));
    assert_eq!(
        lab.invoke(
            re,
            "original",
            "e0_record_read",
            json!({"id":original,"kind":"message"})
        )?["text"],
        "原话甲，不改写"
    );
    assert_eq!(
        lab.invoke(
            re,
            "note",
            "e0_record_read",
            json!({"id":mine["id"],"kind":"handoff"})
        )?["text"],
        "收到的资料"
    );
    assert_eq!(
        lab.invoke(
            re,
            "ok",
            "e0_record_read",
            json!({"id":command,"kind":"receipt"})
        )?["item"]["exitCode"],
        0
    );
    assert_eq!(
        lab.store.read(|db| one(
            db,
            "SELECT COUNT(*) AS n FROM events WHERE kind='record.read' AND member_id='re-1'",
            []
        ))?["n"],
        3
    );
    Ok(())
}

#[test]
fn only_existing_material_references_and_one_call_per_request_are_allowed() -> Result<()> {
    let lab = Lab::new()?;
    let (task, co) = lab.task("请接手")?;
    lab.store.write(|db|{
        db.execute("INSERT INTO media(id,name,type,size,hash,data,message_id,created_at) SELECT 'one','甲','image/png',1,'a',x'00',source,? FROM tasks WHERE id=?",params![now(),task])?;
        Ok(())
    })?;
    assert!(
        lab.invoke(
            &co,
            "bad",
            "e0_task_delegate",
            json!({"member":"re-1","item_id":lab.item(&co)?,"text":"接手","materials":["missing"]})
        )
        .is_err()
    );
    let input = json!({"member":"re-1","item_id":lab.item(&co)?,"text":"接手","materials":["one"]});
    let first = lab.invoke(&co, "d", "e0_task_delegate", input.clone())?;
    assert_eq!(lab.invoke(&co, "d", "e0_task_delegate", input)?, first);
    assert_eq!(
        lab.store.read(|db| one(
            db,
            "SELECT COUNT(*) n FROM jobs WHERE task_id=? AND kind='delegate'",
            [&task]
        ))?["n"],
        1
    );
    assert_eq!(
        lab.store.read(|db| one(
            db,
            "SELECT materials FROM handoffs WHERE id=?",
            [field(&first, "id")]
        ))?["materials"],
        "[\"one\"]"
    );
    Ok(())
}

#[test]
fn goal_creation_tasks_proposals_and_reminders_are_real_records() -> Result<()> {
    let lab = Lab::new()?;
    let (task, co) = lab.task("持续核对目标")?;
    let goal = lab.invoke(
        &co,
        "goal",
        "e0_goal_create",
        json!({"name":"目标核对","goal":"持续核对目标"}),
    )?;
    let p = field(&goal, "id");
    lab.invoke(&co,"intent","e0_goal_understanding",json!({"text":"核对差异","facts":"收到表达","hypotheses":"可能有遗漏","questions":"范围待确认"}))?;
    let q=lab.invoke(&co,"question","e0_human_request",json!({"kind":"question","title":"目标是否明确","text":"是否继续核对","options":["是","否"]}))?;
    let proposal=lab.invoke(&co,"proposal","e0_human_request",json!({"kind":"proposal","title":"变更授权","text":"读取远端","basis":"需要公开资料","grant":{"roots":[]}}))?;
    assert!(
        lab.invoke(
            &co,
            "mix",
            "e0_human_request",
            json!({"kind":"question","title":"确认","text":"变更","goal":"未经用户改动"})
        )
        .is_err()
    );
    assert_ne!(q["id"], proposal["id"]);
    let before = lab.store.read(|db| control::grants(db, p))?;
    assert_eq!(before["roots"], json!([]));
    let child = lab.invoke(
        &co,
        "child",
        "e0_task_create",
        json!({"item_id":lab.item(&co)?,"title":"另做反例","reason":"核对误判","member":"re-1"}),
    )?;
    lab.store.write(|db| {
        let row = one(
            db,
            "SELECT goal_id,parent_id,snapshot FROM tasks WHERE id=?",
            [field(&child, "id")],
        )?;
        assert_eq!(row["goal_id"], p);
        assert_eq!(row["snapshot"], task);
        assert_eq!(row["parent_id"], task);
        db.execute(
            "UPDATE tasks SET state='done' WHERE id=?",
            [field(&child, "id")],
        )?;
        db.execute(
            "UPDATE jobs SET state='done' WHERE task_id=?",
            [field(&child, "id")],
        )?;
        Ok(())
    })?;
    lab.invoke(
        &co,
        "reopen",
        "e0_task_reopen",
        json!({"task":child["id"],"reason":"复测发现原误报"}),
    )?;
    lab.invoke(
        &co,
        "preference",
        "e0_preference_save",
        json!({"text":"先给结论"}),
    )?;
    lab.invoke(
        &co,
        "timer",
        "e0_timer_create",
        json!({"text":"核对目标","due_at":now()+300000,"interval_ms":60000}),
    )?;
    assert_eq!(
        lab.store
            .read(|db| one(db, "SELECT COUNT(*) n FROM follows WHERE goal_id=?", [p]))?["n"],
        2
    );
    let restarted = Store::create(&lab.store.root)?;
    restarted.write(|db| ensemble::init(db, &restarted.root))?;
    assert_eq!(
        restarted.read(|db| one(
            db,
            "SELECT COUNT(*) n FROM jobs WHERE task_id=? AND state='queued' AND kind='repair'",
            [field(&child, "id")]
        ))?["n"],
        1
    );
    assert!(!lab.finish(&co, "问题卡不应重复发布")?);
    Ok(())
}

#[test]
fn verification_rechecks_the_tree_between_hash_and_write() -> Result<()> {
    let lab = Lab::new()?;
    let root = environment::work(&lab.store.root, "core");
    let builds = root.join("target/debug");
    fs::create_dir_all(&builds)?;
    let file = builds.join("候选");
    fs::write(&file, "旧版")?;
    let (task, co) = lab.task("复核构建目录中的候选")?;
    let args = json!({"text":"检查产物"});
    let ask = lab.invoke(&co, "ask", "e0_verify_request", args.clone())?;
    let job = field(&ask, "job_id");
    lab.start(job)?;
    lab.store.write(|db| {
        db.execute("UPDATE jobs SET attempt_id='test' WHERE id=?", [job])?;
        event(
            db,
            "receipt",
            &task,
            "ve-1",
            json!({"attempt_id":"test","stage":"completed",
            "item":{"type":"commandExecution","exitCode":0}}),
        )
    })?;
    let verdict = json!({"method":"重跑","expected":"旧版","observed":"旧版",
        "scope":"产物","gaps":"无","verdict":"supported"});
    let call =
        ensemble::prepare_call(&lab.store, job, "check", "e0_verification_submit", &verdict)?;
    // 另一个连接在摘要完成后占用写锁。原地等长覆盖不改变根目录时间或任务修订。
    let result = thread::scope(|scope| -> Result<_> {
        let pending = lab.store.write(|db| {
            let submit = scope.spawn(move || call.run());
            db.execute("UPDATE tasks SET progress='核对中' WHERE id=?", [&task])?;
            thread::sleep(std::time::Duration::from_millis(50));
            fs::write(&file, "新版")?;
            Ok(submit)
        })?;
        pending.join().unwrap()
    })?;
    assert_eq!(result["stale"], true);
    assert_eq!(result["verdict"], "unknown");
    let reported = lab.store.read(|db| {
        one(
            db,
            "SELECT json_extract(data,'$.current_hash') hash FROM events
             WHERE task_id=? AND kind='verification.submitted'",
            [&task],
        )
    })?;
    assert_eq!(
        reported["hash"],
        lab.store
            .read(|db| environment::tree_digest(db, &lab.store.root, &task))?
    );
    // 已提交的请求按请求号取回，即使工作树已被收走也不再读取。
    fs::remove_dir_all(&root)?;
    assert_eq!(lab.invoke(&co, "ask", "e0_verify_request", args)?, ask);
    Ok(())
}

#[test]
fn verification_rejects_changed_task_or_worktree_before_dispatch() -> Result<()> {
    for change in ["worktree=id", "rev=rev+1"] {
        let lab = Lab::new()?;
        let (task, co) = lab.task("邀请验证者")?;
        let args = json!({"text":"请重跑"});
        let call = ensemble::prepare_call(&lab.store, &co, "ask", "e0_verify_request", &args)?;
        lab.store.write(|db| {
            db.execute(&format!("UPDATE tasks SET {change} WHERE id=?"), [&task])?;
            Ok(())
        })?;
        assert!(call.run().unwrap_err().to_string().contains("依据已变更"));
        assert_eq!(
            lab.store.read(|db| one(
                db,
                "SELECT count(*) n FROM jobs WHERE task_id=? AND kind='verify'",
                [&task]
            ))?["n"],
            0
        );
    }
    Ok(())
}

#[test]
fn verification_binds_the_replay_to_the_immutable_candidate_and_current_tree() -> Result<()> {
    let lab = Lab::new()?;
    let root = environment::work(&lab.store.root, "core");
    environment::init(&root)?;
    for case in ["current", "drift", "missing", "failed", "foreign"] {
        let (task, co) = lab.task("实际复测同一候选")?;
        let file = root.join("结果.txt");
        fs::write(&file, "复测原件")?;
        let submitted = lab.invoke(
            &co,
            "submit",
            "e0_result_submit",
            json!({"text":"候选已运行","evidence":"保存实测","path":"结果.txt","name":"结果"}),
        )?;
        let artifact = field(&submitted, "artifact");
        assert!(!artifact.is_empty());
        assert!(submitted.get("review").is_none());
        let verify = lab.invoke(
            &co,
            "ask",
            "e0_verify_request",
            json!({"text":"读取并复核文件内容","artifact":artifact}),
        )?;
        let verifier = field(&verify, "job_id");
        assert_eq!(verify["recipient"], "ve-1");
        let context = lab.start(verifier)?;
        assert!(context.contains(&sha("复测原件")));
        if case == "drift" {
            fs::write(&file, "已经换版")?;
        }
        lab.store.write(|db|{
            db.execute("UPDATE jobs SET attempt_id=? WHERE id=?",params![case,verifier])?;
            if case!="missing" {
                event(db,"receipt",&task,if case=="foreign"{"en-1"}else{"ve-1"},json!({
                  "attempt_id":case,"stage":"completed","item":{"type":"commandExecution","command":"读取候选","exitCode":if case=="failed"{1}else{0}}
                }))?;
            }
            Ok(())
        })?;
        let result=lab.invoke(verifier,"verdict","e0_verification_submit",json!({
            "method":"读取原文件","expected":"复测原件","observed":"复测原件","scope":"工作环境","gaps":"范围外未核对","verdict":"supported"
        }))?;
        assert_eq!(result["stale"], case == "drift");
        let expected = if case == "current" {
            "supported"
        } else {
            "unknown"
        };
        assert_eq!(result["verdict"], expected);
        let report=lab.store.read(|db|one(db,"SELECT json_extract(data,'$.verdict') verdict,
            json_extract(data,'$.reported_verdict') reported FROM events WHERE kind='verification.submitted' AND task_id=?",[&task]))?;
        assert_eq!(report, json!({"verdict":expected,"reported":"supported"}));
        let record = lab.store.read(|db| {
            one(
                db,
                "SELECT status,hash,path,evidence FROM artifacts WHERE id=?",
                [artifact],
            )
        })?;
        assert_eq!(record["hash"], sha("复测原件"));
        assert_eq!(fs::read_to_string(field(&record, "path"))?, "复测原件");
        match case {
            "current" => {
                assert_eq!(record["status"], "已验证");
                assert!(record["evidence"].as_str().unwrap().contains("读取原文件"));
            }
            "drift" => {
                assert_eq!(result["verdict"], "unknown");
                assert_eq!(record["status"], "形成候选");
                assert!(
                    lab.invoke(
                        &co,
                        "stale",
                        "e0_verify_request",
                        json!({"text":"过期候选","artifact":artifact})
                    )
                    .is_err()
                );
            }
            _ => assert_eq!(record["status"], "证据不足"),
        }
        assert!(!lab.finish(verifier, "复核回执已提交")?);
        let next = lab.store.read(|db| {
            one(
                db,
                "SELECT id,member_id FROM jobs WHERE task_id=? AND kind='feedback'",
                [&task],
            )
        })?;
        assert_eq!(next["member_id"], "co-1");
        assert!(lab.start(field(&next, "id"))?.contains("复核回执已提交"));
    }
    Ok(())
}

#[test]
fn direct_user_correction_revokes_old_request_and_broken_config_only_affects_owner() -> Result<()> {
    let lab = Lab::new()?;
    let file = lab.store.root.join("groups/core/members/re-1/AGENT.md");
    fs::write(&file, [0xff, 0xfe])?;
    let (task, co) = lab.task("调整范围")?;
    assert!(lab.start(&co)?.contains("协调者"));
    assert!(
        lab.invoke(
            &co,
            "d",
            "e0_task_delegate",
            json!({"member":"re-1","item_id":lab.item(&co)?,"text":"配置不可用"})
        )
        .is_err()
    );
    let delegated = lab.invoke(
        &co,
        "e",
        "e0_task_delegate",
        json!({"member":"en-1","item_id":lab.item(&co)?,"text":"独立实现"}),
    )?;
    let en = field(&delegated, "job_id");
    assert!(lab.start(en)?.contains("独立实现"));
    lab.store
        .write(|db| ingress::send(db, &json!({"text":"停下原方案，按原话核对","task_id":task})))?;
    assert!(lab.finish(en, "失效结论").is_err());
    assert!(
        lab.invoke(en, "old", "e0_plan_submit", json!({"text":"失效路线"}))
            .is_err()
    );
    assert_eq!(fs::read(&file)?, [0xff, 0xfe]);
    Ok(())
}

#[test]
fn role_and_revision_are_checked_again_when_a_pending_call_arrives() -> Result<()> {
    for revoke in ["grant", "disabled"] {
        let lab = Lab::new()?;
        let shared = tempfile::tempdir()?;
        let dir = shared.path().canonicalize()?;
        let grant = |rev, roots: Value| {
            lab.store.write(|db| {
                approval::seed(db)?;
                let p = control::apply(
                    db,
                    &lab.store.root,
                    &json!({
                        "action":"grant","id":"","rev":rev,"grant":{"roots":roots}
                    }),
                )?;
                if p["pending"] == true {
                    return e0d::approval::approve(db, &lab.store.root, &approval::sign(db, &p)?);
                }
                Ok(p)
            })
        };
        grant(1, json!([dir]))?;
        let (task, co) = lab.task("委派复核")?;
        let delegated = lab.invoke(
            &co,
            "delegate",
            "e0_task_delegate",
            json!({"member":"re-1","item_id":lab.item(&co)?,"text":"核验"}),
        )?;
        let job = field(&delegated, "job_id");
        lab.start(job)?;
        lab.invoke(
            job,
            "submit",
            "e0_plan_submit",
            json!({"text":"核对复验条件"}),
        )?;
        let request = lab.invoke(
            job,
            "check",
            "e0_check_request",
            json!({"text":"核对复验条件"}),
        )?;
        let check = field(&request, "job_id");
        lab.start(check)?;
        if revoke == "grant" {
            grant(2, json!([]))?;
        } else {
            lab.invoke(
                &co,
                "disable",
                "e0_member_state",
                json!({"member":"re-1","status":"disabled","reason":"停止核验"}),
            )?;
        }
        // 直接走宿主端的服务函数。即使客户端缓存了工具定义、沿用旧请求号，也不能再调用。
        assert!(
            lab.invoke(
                job,
                "submit",
                "e0_plan_submit",
                json!({"text":"核对复验条件"})
            )
            .is_err()
        );
        assert!(
            lab.invoke(
                job,
                "new",
                "e0_task_create",
                json!({"title":"追加任务","reason":"过时依据"})
            )
            .is_err()
        );
        assert!(
            lab.invoke(
                check,
                "late",
                "e0_correction",
                json!({"text":"追加检查","evidence":"过时结果"})
            )
            .is_err()
        );
        assert!(lab.finish(job, "不应再发布").is_err());
        lab.store.read(|db| {
            assert_eq!(
                one(
                    db,
                    "SELECT count(*) n FROM tasks WHERE parent_id=?",
                    [&task]
                )?["n"],
                0
            );
            assert_eq!(
                one(
                    db,
                    "SELECT count(*) n FROM handoffs WHERE task_id=? AND kind='correction'",
                    [&task]
                )?["n"],
                0
            );
            assert_eq!(
                query(
                    db,
                    "SELECT call_id FROM member_calls WHERE job_id IN (?,?) ORDER BY call_id",
                    [job, check]
                )?,
                [json!({"call_id":"check"}), json!({"call_id":"submit"})]
            );
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
fn manual_merge_consumes_only_the_draft_it_reconciled() -> Result<()> {
    let lab = Lab::new()?;
    let start = lab.config("en-1")?;
    let base = field(&start, "rev");
    let text = field(&start, "text");
    let first = lab.save("en-1", base, &format!("{text}\n先提交的方向"))?;
    let left = lab.save("en-1", base, &format!("{text}\n第二个窗口"))?;
    let right = lab.save("en-1", base, &format!("{text}\n第三个窗口"))?;
    let left_id = field(&left, "draft_id");
    let right_id = field(&right, "draft_id");
    assert!(!left_id.is_empty() && !right_id.is_empty() && left_id != right_id);
    let resolve = |rev: &str, draft: &str, body: &str| {
        lab.store.write(|db| {
            ensemble::save_config_with_draft(db, &lab.store.root, "en-1", rev, body, draft)
        })
    };
    let combined = format!("{}\n合并第二个窗口的修改", field(&first, "text"));
    let saved = resolve(field(&first, "rev"), left_id, &combined)?;
    assert_eq!(saved["text"], combined);
    assert_eq!(saved["draft_id"], right_id);
    assert_eq!(saved["draft"], right["draft"]);
    // 再次并发时，用最新草稿替代自己那份，不丢本次输入，也不复活上次草稿。
    let edited = format!("{combined}\n已合并第三个窗口");
    let retry = resolve(field(&first, "rev"), right_id, &edited)?;
    assert_eq!(retry["conflict"], true);
    assert_eq!(retry["draft"], edited);
    let merged = format!("{edited}\n人工确认的新内容");
    let done = resolve(field(&retry, "rev"), field(&retry, "draft_id"), &merged)?;
    assert_eq!(done["text"], merged);
    let reopened = lab.config("en-1")?;
    assert_eq!(reopened["text"], merged);
    assert!(reopened.get("draft").is_none() && reopened.get("draft_id").is_none());
    Ok(())
}

#[test]
fn nonblocking_idea_is_visible_without_requesting_a_decision() -> Result<()> {
    let lab = Lab::new()?;
    let (_, job) = lab.task("有没有值得继续讨论的方向")?;
    let idea = lab.invoke(
        &job,
        "idea",
        "e0_human_request",
        json!({"kind":"idea","title":"一个方向","text":"先核对原始材料"}),
    )?;
    let view = lab.store.read(|db| e0d::view::read(db, &json!({})))?;
    assert_eq!(view["decisions"][0]["id"], idea["id"]);
    assert_eq!(view["decisions"][0]["status"], "新想法");
    assert_eq!(view["notices"], json!([]));
    assert!(
        lab.invoke(
            &job,
            "fake",
            "e0_human_request",
            json!({"kind":"idea","title":"改目标","text":"不能自动改变","goal":"不同的目标"})
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn capability_upgrade_preserves_other_sections_manual_lines_drafts_and_inflight_snapshot()
-> Result<()> {
    let lab = Lab::new()?;
    let member = "co-1";
    let before = lab.config(member)?;
    let old = concat!(
        "# 原名称\n\n## 角色\n人类指定角色\n\n## 能力\n\n",
        "- 提交完成声明和可核对依据，自动送交检查。文件成果同时提供相对路径与名称。\n",
        "- 提交行动计划或修订及其依据，自动送给对应检查者。\n",
        "- 提交完成声明与依据，文件成果提供相对路径和名称。修复时用 repair 指明纠正号、根因、原失败条件和应保持的反向用例，自动交给检查者和独立验证者。\n",
        "- 按预期结果与依据委派本项工作。member 指本群研究者或工程师，跨群改用 group 和当前任务修订 rev，可附成果和依赖。\n",
        "- 将中途判断或草案送给本人的检查者，收到反馈后继续。\n",
        "- 用反例或纠正重开本群同项目中已结束的任务。\n",
        "- 人类另行指定的能力说明\n\n## 职责\n人类指定职责\n\n## 规范\n人类指定规范\n",
    );
    let legacy = lab.save(member, field(&before, "rev"), old)?;
    let draft = lab.save(member, field(&before, "rev"), &format!("{old}另一扇窗口\n"))?;
    let (_, running) = lab.task("既有工作")?;
    lab.store.write(|db| ensemble::init(db, &lab.store.root))?;
    let current = lab.config(member)?;
    assert_ne!(current["rev"], legacy["rev"]);
    assert_eq!(current["draft_id"], draft["draft_id"]);
    assert_eq!(current["draft"], draft["draft"]);
    let text = field(&current, "text");
    assert!(text.starts_with(old.split_once("## 能力").unwrap().0));
    assert!(text.ends_with(old.split_once("## 职责").unwrap().1));
    assert!(text.contains("人类另行指定的能力说明"));
    assert!(text.contains("修复时用 repair"));
    assert!(text.contains("e0_check_request 或 e0_verify_request"));
    assert!(!text.contains("文件成果同时提供相对路径"));
    assert!(!text.contains("自动送给") && !text.contains("自动交给检查者"));
    assert!(text.contains("先开始工作，再按 item_id 委派"));
    assert!(!text.contains("按预期结果与依据委派") && !text.contains("收到反馈后继续"));
    assert!(!text.contains("同项目"));
    assert!(lab.start(&running)?.contains(old));
    lab.store.write(|db| ensemble::init(db, &lab.store.root))?;
    assert_eq!(lab.config(member)?["rev"], current["rev"]);
    let (_, next) = lab.task("下一项工作")?;
    assert!(lab.start(&next)?.contains(&text.replace("{{称呼}}", "e0")));
    Ok(())
}

#[test]
fn image_findings_must_match_the_members_delivered_picture() -> Result<()> {
    let lab = Lab::new()?;
    let (task, job) = lab.task("逐张分析图片")?;
    lab.store.write(|db|{
        db.execute("UPDATE jobs SET attempt_id='A-current' WHERE id=?",[&job])?;
        for (item,mime) in [("pic","image/png"),("sound","audio/wav"),("metadata","image/png")]{
            db.execute("INSERT INTO media(id,name,type,size,hash,data,message_id,created_at) SELECT ?,?,?,1,'a',x'00',source,? FROM tasks WHERE id=?",params![item,item,mime,now(),task])?;
        }
        for (attempt,member) in [("A-prior","co-1"),("A-current","re-1")] {
            event(db,"accepted",&task,member,json!({"attempt_id":attempt,"media_ids":["pic"]}))?;
        }
        Ok(())
    })?;
    let record = |call: &str, item: &str| {
        lab.invoke(
            &job,
            call,
            "e0_media_analysis",
            json!({"media_id":item,"result":"只在正文里出现的观察"}),
        )
    };
    assert!(record("old", "pic").is_err());
    lab.store.write(|db|{
        event(db,"accepted",&task,"co-1",json!({"attempt_id":"A-current","media_ids":["pic","sound"],"metadata_ids":["metadata"]}))?;
        Ok(())
    })?;
    assert!(record("audio", "sound").is_err());
    assert!(record("preview", "metadata").is_err());
    let ok = record("answer", "pic")?;
    assert_eq!(record("answer", "pic")?, ok);
    assert!(record("repeat", "pic").is_err());
    lab.store.read(|db|{
        let row=one(db,"SELECT e.data,r.member_id,r.result FROM media_results r JOIN events e ON r.receipt=e.id WHERE r.receipt=?",[field(&ok,"id")])?;
        assert_eq!(row["member_id"],"co-1");
        assert_eq!(row["result"],"只在正文里出现的观察");
        assert!(!field(&row,"data").contains("只在正文"));
        Ok(())
    })
}

#[cfg(target_os = "macos")]
#[test]
fn code_mode_uses_member_permissions_and_receipts() -> Result<()> {
    use e0d::codemode;
    use std::sync::atomic::{AtomicBool, Ordering};
    let lab = Lab::new()?;
    let (_, job) = lab.task("协作验收样本")?;
    let mut tools = lab.store.read(|db| ensemble::tools(db, "co-1"))?;
    codemode::prepare(&mut tools);
    assert_eq!(
        tools.iter().filter(|op| op["name"] == "e0_code").count(),
        1,
        "请先在 desktop 运行 node scripts/build.mjs"
    );
    let stop = AtomicBool::new(false);
    let execute = |id: &str, args: Value| {
        codemode::dispatch(&tools, &stop, id, "e0_code", args, |key, name, input| {
            lab.invoke(&job, key, name, input)
        })
    };
    let value = execute(
        "a",
        json!({"code":"async()=>[typeof process,typeof require,typeof fetch,typeof Deno,typeof Bun,typeof WebSocket,typeof globalThis.fs]"}),
    )?;
    assert_eq!(value, json!(vec!["undefined"; 7]));
    let types = execute("b", json!({"query":"e0_member_message"}))?;
    assert!(types.as_str().unwrap().contains("text: string"));
    let code = json!({"code":r#"async()=>{
        const r=await codemode.e0_record_search({query:'协作验收样本',kind:'message'})
        const item=await codemode.e0_record_read({id:r.records[0].id,kind:'message'})
        await codemode.e0_member_message({member:'re-1',text:item.text})
        return item.text
    }"#});
    for _ in 0..2 {
        assert_eq!(execute("same", code.clone())?, "协作验收样本")
    }
    assert_eq!(
        lab.store.read(|db| one(
            db,
            "SELECT count(*) n FROM handoffs WHERE recipient='re-1' AND source_job=?",
            [&job]
        ))?["n"],
        1
    );
    for op in [
        "codemode.e0_member_message({member:'en-1',text:'x',actor:'co-1'})",
        "codemode.e0_code({code:'1'})",
        "codemode.e0_board_read({id:'fake'})",
        "codemode.e0_record_read({kind:'message',id:'other'})",
    ] {
        assert!(execute("denied", json!({"code":format!("async()=>{op}")})).is_err())
    }
    let paused = codemode::dispatch(
        &tools,
        &stop,
        "pause",
        "e0_code",
        json!({"code":"async()=>{for(;;)await codemode.e0_record_search({query:'a'})}"}),
        |_, _, _| Ok(json!({"goal_control":{"status":"人工暂停"}})),
    )?;
    assert_eq!(paused["completed"], json!(["e0_record_search"]));
    let start = std::time::Instant::now();
    std::thread::scope(|s| {
        s.spawn(|| {
            std::thread::sleep(std::time::Duration::from_millis(350));
            stop.store(true, Ordering::Release);
        });
        assert!(execute("stop", json!({"code":"async()=>{while(true){}}"})).is_err());
    });
    assert!(start.elapsed().as_secs() < 4);
    Ok(())
}
