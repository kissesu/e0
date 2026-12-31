//! 在独立数据库里走原始消息、队列、任务交接、成果与关闭流程，不启动真实模型。
use anyhow::{Context, Result};
use e0d::{
    control,
    db::{self, Store, field, one, parsed, query},
    ensemble, environment, ingress, queue,
};
use rusqlite::params;
use serde_json::{Value, json};
use std::fs;
use tempfile::TempDir;

struct Team {
    _temp: TempDir,
    store: Store,
}

impl Team {
    fn new() -> Result<Self> {
        let dir = tempfile::tempdir()?;
        let store = Store::create(&dir.path().join("data"))?;
        store.write(|db| ensemble::init(db, &store.root))?;
        Ok(Self { _temp: dir, store })
    }

    fn start(&self, task: &str, kind: &str) -> Result<Value> {
        self.store.write(|db|{
            let job:String=db.query_row("SELECT id FROM jobs WHERE task_id=? AND kind=? AND state='queued' ORDER BY rowid LIMIT 1",
                params![task,kind],|r|r.get(0)).with_context(||format!("未找到待领取工作 {kind}"))?;
            ensemble::capture(db,&self.store.root,task)?;
            let mut j=queue::claim(db,&job,false)?;
            j["context"]=ensemble::context(db,&job)?.into();
            queue::begin(db,&job,field(&j,"attempt_id"))?;
            Ok(j)
        })
    }

    fn goal(&self) -> Result<Value> {
        let receipt = self
            .store
            .write(|db| ingress::send(db, &json!({"text":"仅核心群可见的私人委托"})))?;
        let mut j = self.start(field(&receipt, "task_id"), "human")?;
        let p = self.invoke(
            &j,
            "e0_goal_create",
            json!({"name":"核对","goal":"实测差异"}),
        )?;
        j["goal_id"] = p["id"].clone();
        Ok(j)
    }

    fn invoke(&self, job: &Value, name: &str, args: Value) -> Result<Value> {
        self.call(job, &db::id("C"), name, args)
    }
    fn call(&self, job: &Value, call: &str, name: &str, args: Value) -> Result<Value> {
        ensemble::prepare_call(&self.store, field(job, "job_id"), call, name, &args)?.run()
    }
    fn plan(&self, job: &Value, titles: &[&str]) -> Result<()> {
        self.invoke(
            job,
            "e0_work_start",
            json!({"project":"资料","items":titles}),
        )?;
        Ok(())
    }
    fn item(&self, job: &Value, group: &str) -> Result<Value> {
        let task = field(job, "id");
        let list = self
            .store
            .read(|db| e0d::view::read(db, &json!({"kind":"checklist","task_id":task})))?;
        if list["mode"] == "question" {
            self.plan(job, &["独立复核"])?;
        }
        let row=self.store.read(|db|one(db,"SELECT id FROM work_items WHERE list_id=?1 AND section='do'
            AND owner='' AND reserved_group IN ('',?2) ORDER BY reserved_group=?2 DESC,rowid LIMIT 1",params![field(&list,"task_id"),group]))?;
        Ok(row["id"].clone())
    }
    fn group(&self, job: &Value, name: &str, temp: bool) -> Result<String> {
        let mut args = json!({"name":name,"work_scope":"核对当前目标的材料","mission":"实测","reason":"交叉验证",
            "temporary":temp,"exit_when":"将结果交给创建者"});
        if temp {
            args["item_id"] = self.item(job, "")?;
        }
        let value = self.invoke(job, "e0_group_create", args)?;
        Ok(field(&value, "id").to_owned())
    }
    fn prepare(&self, group: &str) -> Result<()> {
        environment::init(&environment::work(&self.store.root, group))?;
        self.store
            .write(|db| ensemble::prepared(db, &self.store.root, group))
    }
    fn assign(&self, job: &Value, g: &str) -> Result<Value> {
        self.invoke(
            job,
            "e0_task_delegate",
            json!({"item_id":self.item(job,g)?,"group":g,"rev":job["rev"],"text":"独立完成并交回实测结果"}),
        )
    }
    fn receive(&self, d: &Value) -> Result<Value> {
        let kind = if d["mode"] == "delegate" {
            "group_delegate"
        } else {
            "group_handoff"
        };
        let mut j = self.start(field(d, "target_task"), kind)?;
        j["accept"] = self.invoke(
            &j,
            "e0_task_claim",
            json!({"delegation":d["id"],"rev":d["rev"]}),
        )?;
        if j["accept"]["end_turn"] == true {
            assert!(j["work_item"].is_null());
            let claim = j["accept"].clone();
            assert!(!self.finish(&j, "")?);
            j = self.start(field(d, "target_task"), "work_resume")?;
            assert_eq!(j["work_item"], claim["item_id"]);
            j["accept"] = claim;
        }
        Ok(j)
    }
    fn finish(&self, j: &Value, text: &str) -> Result<bool> {
        self.store
            .write(|db| {
                let job = field(j, "job_id");
                let attempt = field(j, "attempt_id");
                assert!(queue::returned(db, job, attempt, text)?);
                let visible = ensemble::finish(db, &self.store.root, job, text)?;
                if visible {
                    db::message(
                        db,
                        field(j, "id"),
                        field(j, "worker"),
                        "answer",
                        text,
                        json!({}),
                    )?;
                }
                assert!(queue::delivered(db, job, attempt)?);
                Ok(visible)
            })
            .and_then(|visible| {
                let task = self.task(j)?;
                if task["state"] == "done" && field(&task, "worktree").starts_with("W-") {
                    environment::cleanup(&self.store, &task)?;
                }
                Ok(visible)
            })
    }
    fn task(&self, job: &Value) -> Result<Value> {
        self.store
            .read(|db| one(db, "SELECT * FROM tasks WHERE id=?", [field(job, "id")]))
    }
    fn lifecycle(&self, g: &str) -> Result<Value> {
        self.store.read(|db|one(db,"SELECT l.*,g.status FROM group_lifecycle l JOIN groups g ON l.group_id=g.id WHERE g.id=?",[g]))
    }
    fn settle(&self) -> Result<()> {
        self.store.write(ensemble::settle)
    }
    fn close(&self, j: &Value, g: &str) -> Result<Value> {
        self.invoke(
            j,
            "e0_group_release",
            json!({"group":g,"reason":"交付完毕"}),
        )
    }
}

#[test]
fn recursive_groups_inherit_only_the_live_intersection_and_keep_human_records_private() -> Result<()>
{
    let t = Team::new()?;
    let core = t.goal()?;
    t.plan(&core, &["调查", "独立调查", "复查"])?;
    let goal = field(&core, "goal_id");
    let base = t._temp.path().canonicalize()?.join("资料");
    let shared = base.join("授权的子目录");
    fs::create_dir_all(&shared)?;
    t.store.write(|db| {
        db.execute(
            "UPDATE goals SET grant_json=? WHERE id=?",
            params![json!({"roots":[base]}).to_string(), goal],
        )?;
        Ok(())
    })?;
    let spec = json!({"name":"调查群","mission":"验证","exit_when":"交回结论","temporary":false,"reason":"核对","work_scope":"调查案例","scope":{"roots":[shared],"board_write":false}});
    let created = t.call(&core, "group", "e0_group_create", spec.clone())?;
    assert_eq!(t.call(&core, "group", "e0_group_create", spec)?, created);
    let g = field(&created, "id");
    assert_eq!(created["members"].as_array().unwrap().len(), 7);
    assert_eq!(created["members"][4]["checks"], created["members"][0]["id"]);
    assert!(
        t.store
            .write(|db| ensemble::prepared(db, &t.store.root, g))
            .is_err()
    );
    let d = t.assign(&core, g)?;
    assert_eq!(d["state"], "pending");
    assert!(
        t.store
            .read(|db| ensemble::tools(db, &format!("{g}-co-1")))
            .is_err()
    );
    t.prepare(g)?;
    let recv = t.receive(&d)?;
    let available = t
        .store
        .read(|db| ensemble::tools(db, field(&recv, "worker")))?;
    assert!(
        !available
            .iter()
            .any(|tool| tool["name"] == "e0_board_post" || tool["name"] == "e0_human_request")
    );
    assert!(available.iter().any(|tool| tool["name"] == "e0_board_read"));
    let context = field(&recv, "context");
    assert!(context.contains(field(&d, "id")));
    assert!(!context.contains("仅核心群可见"));
    assert!(field(&recv, "source").is_empty());
    assert_eq!(recv["snapshot"], core["snapshot"]);
    assert_eq!(
        parsed(field(&recv, "grants")),
        json!({"roots":[shared],"runtimes":{"ios_simulator":false,"docker":false}})
    );
    assert!(
        t.invoke(
            &recv,
            "e0_record_read",
            json!({"kind":"message","id":core["source"]})
        )
        .is_err()
    );
    assert_eq!(
        t.invoke(&recv, "e0_record_search", json!({"query":"仅核心群可见"}))?["records"],
        json!([])
    );
    assert!(
        t.invoke(
            &recv,
            "e0_human_request",
            json!({"kind":"question","title":"问题","text":"回复"})
        )
        .is_err()
    );
    assert!(
        t.invoke(&recv, "e0_board_post", json!({"type":"help","text":"越权"}))
            .is_err()
    );
    for request in [json!({"board_write":true}), json!({"roots":[base]})] {
        assert!(t.invoke(&recv,"e0_group_create",json!({"name":"越权","mission":"验证","exit_when":"交回结论","temporary":false,"reason":"核对","work_scope":"调查案例","scope":request})).is_err());
    }
    let nested = t.group(&recv, "独立调查", true)?;
    t.prepare(&nested)?;
    let added = t.invoke(
        &recv,
        "e0_member_add",
        json!({"role":"re","name":"复现实验"}),
    )?;
    assert!(field(&added, "id").starts_with(g));
    assert!(field(&added, "checker").starts_with(g));
    let task = t.invoke(
        &recv,
        "e0_task_create",
        json!({"item_id":t.item(&recv,"")?,"title":"复查","reason":"对照","member":added["id"]}),
    )?;
    let researcher = t.start(field(&task, "id"), "autonomous")?;
    assert!(t.group(&researcher, "错误创建", false).is_err());
    t.store.write(|db| {
        assert_eq!(
            ensemble::effective_grant(db, goal, &nested)?["roots"],
            json!([shared])
        );
        db.execute(
            "UPDATE goals SET grant_json=? WHERE id=?",
            params![json!({"roots":[]}).to_string(), goal],
        )?;
        assert_eq!(
            ensemble::effective_grant(db, goal, &nested)?["roots"],
            json!([])
        );
        assert_eq!(
            one(db, "SELECT count(*) n FROM groups WHERE id='core'", [])?["n"],
            1
        );
        Ok(())
    })?;
    let other = t.goal()?;
    assert!(t.assign(&other, g).is_err());
    assert!(t.close(&other, g).is_err());
    assert!(t.close(&core, "core").is_err());
    Ok(())
}

#[test]
fn only_creator_signs_configs_and_an_existing_assignment_keeps_its_snapshot() -> Result<()> {
    let t = Team::new()?;
    let core = t.goal()?;
    let g = t.group(&core, "复现群", false)?;
    let config = t.invoke(&core, "e0_group_config", json!({"group":g}))?;
    let body = format!("{}\n早期规范\n", field(&config, "text"));
    let first = t.invoke(
        &core,
        "e0_group_config",
        json!({"group":g,"text":body,"rev":config["rev"]}),
    )?;
    let d = t.assign(&core, &g)?;
    let updated = format!("{}\n后续规范\n", field(&first, "text"));
    let second = t.invoke(
        &core,
        "e0_group_config",
        json!({"group":g,"text":updated,"rev":first["rev"]}),
    )?;
    let conflict = t.invoke(
        &core,
        "e0_group_config",
        json!({"group":g,"text":body,"rev":first["rev"]}),
    )?;
    assert_eq!(conflict["conflict"], true);
    assert_eq!(conflict["rev"], second["rev"]);
    t.prepare(&g)?;
    let recv = t.receive(&d)?;
    assert!(field(&recv, "context").contains("早期规范"));
    assert!(!field(&recv, "context").contains("后续规范"));
    assert!(
        t.invoke(&recv, "e0_group_config", json!({"group":g}))
            .is_err()
    );
    assert!(
        t.invoke(&recv, "e0_group_config", json!({"group":"core"}))
            .is_err()
    );
    let key = format!("{g}-en-1");
    let agent = t.invoke(&core, "e0_group_config", json!({"group":g,"member":key}))?;
    let text = field(&agent, "text").replace("## 能力", "## 能力\n未经授予的能力");
    let actual = t.invoke(
        &core,
        "e0_group_config",
        json!({"group":g,"member":key,"rev":agent["rev"],"text":format!("{text}\n复核当前材料")}),
    )?;
    assert!(!field(&actual, "text").contains("未经授予的能力"));
    assert!(field(&actual, "text").contains("复核当前材料"));
    t.store.read(|db|{
        let signature=one(db,"SELECT member_id,json_extract(data,'$.member_id') subject FROM events WHERE group_id=? AND kind='config.saved' ORDER BY seq DESC LIMIT 1",[&g])?;
        assert_eq!(signature["member_id"],"co-1");
        assert_eq!(signature["subject"],key);
        Ok(())
    })?;
    fs::write(
        t.store.root.join("groups").join(&g).join("GROUP.md"),
        format!("{}\n未经创建团队署名的改稿", field(&second, "text")),
    )?;
    let unsigned = t.invoke(&core, "e0_group_config", json!({"group":g}))?;
    assert_eq!(unsigned["signed_rev"], second["rev"]);
    let another = t.store.write(|db| {
        ingress::send(
            db,
            &json!({"text":"进入下一项工作","goal_id":core["goal_id"]}),
        )
    })?;
    let co = t.start(field(&another, "task_id"), "human")?;
    let next = t.receive(&t.assign(&co, &g)?)?;
    assert!(field(&next, "context").contains("后续规范"));
    assert!(!field(&next, "context").contains("未经创建团队署名的改稿"));
    Ok(())
}

#[test]
fn delegation_waits_for_a_real_claim_and_returns_each_artifact_once_after_restart() -> Result<()> {
    let t = Team::new()?;
    let core = t.goal()?;
    let g = t.group(&core, "交付群", true)?;
    t.prepare(&g)?;
    assert!(
        t.invoke(
            &core,
            "e0_task_delegate",
            json!({"item_id":t.item(&core,&g)?,"group":g,"text":"过期","rev":2})
        )
        .is_err()
    );
    let d = t.assign(&core, &g)?;
    assert!(!t.finish(&core, "已经交出")?);
    assert_eq!(t.task(&core)?["state"], "waiting");
    let job = t.start(field(&d, "target_task"), "group_delegate")?;
    assert!(
        t.invoke(
            &job,
            "e0_result_submit",
            json!({"text":"未经接手","evidence":"无"})
        )
        .is_err()
    );
    assert!(
        t.invoke(&job, "e0_task_claim", json!({"delegation":d["id"],"rev":2}))
            .is_err()
    );
    let claim = t.invoke(&job, "e0_task_claim", json!({"delegation":d["id"],"rev":1}))?;
    let progress = t.invoke(
        &job,
        "e0_task_progress",
        json!({"delegation":d["id"],"rev":claim["rev"],"state":"progress","text":"正在复验"}),
    )?;
    assert_eq!(progress["rev"], 3);
    let file = environment::candidate(&t.store.root, &job).join("复验.txt");
    fs::write(&file, "实测完成")?;
    let result = t.invoke(
        &job,
        "e0_result_submit",
        json!({"text":"核对实测结果","evidence":"本地文件","path":"复验.txt"}),
    )?;
    assert!(!t.finish(&job, "已提交结果")?);
    assert_eq!(t.task(&job)?["state"], "done");
    let reloaded = Store::create(&t.store.root)?;
    reloaded.write(|db| ensemble::init(db, &reloaded.root))?;
    reloaded.write(ensemble::settle)?;
    t.settle()?;
    let resumed = t.start(field(&core, "id"), "group_result")?;
    assert!(field(&resumed, "context").contains("正在复验"));
    assert!(field(&resumed, "context").contains(field(&result, "artifact")));
    assert!(t.finish(&resumed, "人类收到经核对的结果")?);
    assert!(t.start(field(&core, "id"), "group_result").is_err());
    t.store.read(|db| {
        let messages = query(db, "SELECT text FROM messages WHERE role='core'", [])?;
        assert_eq!(
            messages,
            json!([{"text":"人类收到经核对的结果"}])
                .as_array()
                .unwrap()
                .clone()
        );
        let returned = one(
            db,
            "SELECT count(*) n FROM events WHERE kind='task.returned'",
            [],
        )?;
        assert_eq!(returned["n"], 1);
        let record = one(
            db,
            "SELECT artifacts FROM group_delegations WHERE id=?",
            [field(&d, "id")],
        )?;
        assert_eq!(
            parsed(field(&record, "artifacts"))[0]["hash"],
            db::sha("实测完成")
        );
        Ok(())
    })?;
    Ok(())
}

#[test]
fn handoff_keeps_the_author_pending_actions_and_original_return_path() -> Result<()> {
    let t = Team::new()?;
    let core = t.goal()?;
    let first = t.group(&core, "前组", true)?;
    let next = t.group(&core, "承接组", false)?;
    t.prepare(&first)?;
    t.prepare(&next)?;
    let d = t.assign(&core, &first)?;
    let initial = t.receive(&d)?;
    let owner = field(&initial, "worker");
    let transfer=t.invoke(&core,"e0_group_handoff",json!({"task":initial["id"],"rev":1,"mode":"merge","reason":"将核验并入第二组","group":next}))?;
    assert_eq!(t.task(&initial)?["state"], "running");
    let reassign = json!({"task":transfer["target_task"],"rev":1,"mode":"split","reason":"尝试再次拆分","group":first});
    assert!(
        t.invoke(&core, "e0_group_handoff", reassign).is_err(),
        "接收方尚未接手，不能再次移交"
    );
    let before = t.invoke(
        &initial,
        "e0_task_progress",
        json!({"delegation":d["id"],"rev":2,"state":"progress","text":"已收到合并请求"}),
    )?;
    assert_eq!(before["state"], "progress");
    let received = t.receive(&transfer)?;
    assert!(
        received["accept"]["actions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["state"] == "sent" && v["attempt_id"] == initial["attempt_id"])
    );
    assert_eq!(t.task(&initial)?["state"], "stopped");
    assert_eq!(t.task(&initial)?["group_id"], first);
    assert!(
        t.invoke(&initial, "e0_plan_submit", json!({"text":"过期的继续执行"}))
            .is_err()
    );
    t.store.write(|db| {
        assert!(!queue::returned(
            db,
            field(&initial, "job_id"),
            field(&initial, "attempt_id"),
            "迟到的旧结果"
        )?);
        let transition = one(
            db,
            "SELECT * FROM group_delegations WHERE id=?",
            [field(&d, "id")],
        )?;
        assert_eq!(transition["target_task"], received["id"]);
        assert_eq!(transition["to_group"], next);
        assert_eq!(
            one(
                db,
                "SELECT member_id FROM attempts WHERE id=?",
                [field(&initial, "attempt_id")]
            )?["member_id"],
            owner
        );
        Ok(())
    })?;
    t.close(&core, &first)?;
    assert!(!t.finish(&core, "等待实际结果")?);
    environment::cleanup(&t.store, &t.task(&initial)?)?;
    t.settle()?;
    assert_eq!(t.lifecycle(&first)?["stage"], "releasing");
    assert!(!t.finish(&received, "新群完成，原任务记录仍可追溯")?);
    t.settle()?;
    let result = t.start(field(&core, "id"), "group_result")?;
    assert!(field(&result, "context").contains("新群完成"));
    assert!(!field(&result, "context").contains("迟到的旧结果"));
    assert!(t.finish(&result, "核对后确认")?);
    assert!(t.start(field(&core, "id"), "group_result").is_err());
    Ok(())
}

#[test]
fn pending_work_can_finish_during_close_and_unstaffed_public_tasks_do_not_hold_resources()
-> Result<()> {
    let t = Team::new()?;
    let core = t.goal()?;
    t.plan(&core, &["原有任务", "追加核对"])?;
    let g = t.group(&core, "临时群", true)?;
    let d = t.assign(&core, &g)?;
    t.close(&core, &g)?;
    assert!(t.assign(&core, &g).is_err());
    assert_eq!(t.lifecycle(&g)?["stage"], "preparing");
    t.prepare(&g)?;
    let job = t.receive(&d)?;
    assert_eq!(t.lifecycle(&g)?["stage"], "closing");
    t.settle()?;
    assert!(t.group(&job, "不应扩展", true).is_err());
    assert!(!t.finish(&job, "已完成原有任务")?);
    environment::cleanup(&t.store, &t.task(&job)?)?;
    t.store.write(|db|{
        db.execute("INSERT INTO tasks(id,flow_id,goal_id,group_id,member_id,source,parent_id,title,state,goal_rev,created_at,updated_at,origin,snapshot,public)
           SELECT 'public',flow_id,goal_id,group_id,'','',id,'公开工作','waiting',goal_rev,created_at,updated_at,'board',snapshot,1 FROM tasks WHERE id=?",
           [field(&job,"id")])?;
        Ok(())
    })?;
    t.settle()?;
    assert_eq!(t.lifecycle(&g)?["stage"], "releasing");
    t.store.read(|db| {
        assert_eq!(
            one(
                db,
                "SELECT count(*) n FROM members WHERE group_id=? AND status<>'disabled'",
                [&g]
            )?["n"],
            0
        );
        assert_eq!(
            one(db, "SELECT state FROM tasks WHERE id='public'", [])?["state"],
            "waiting"
        );
        Ok(())
    })?;
    Ok(())
}

#[test]
fn cascade_closes_children_first_retains_stable_artifacts_and_reassigns_persistent_groups()
-> Result<()> {
    let t = Team::new()?;
    let core = t.goal()?;
    t.plan(&core, &["整合", "对照"])?;
    let g = t.group(&core, "整合", true)?;
    t.prepare(&g)?;
    let parent = t.receive(&t.assign(&core, &g)?)?;
    let nested = t.group(&parent, "对照", true)?;
    let permanent = t.group(&parent, "长期", false)?;
    t.prepare(&permanent)?;
    t.prepare(&nested)?;
    let file = environment::candidate(&t.store.root, &parent).join("提取.awk");
    fs::write(file, "{ print $1 }")?;
    let submitted = t.invoke(
        &parent,
        "e0_result_submit",
        json!({"text":"已提取","path":"提取.awk","evidence":"可复用工具"}),
    )?;
    let artifact = field(&submitted, "artifact");
    assert!(!t.finish(&parent, "已交付")?);
    assert!(
        t.invoke(
            &core,
            "e0_group_release",
            json!({"group":g,"reason":"核对","tools":["不存在"]})
        )
        .is_err()
    );
    t.invoke(
        &core,
        "e0_group_release",
        json!({"group":g,"reason":"核对","tools":[artifact]}),
    )?;
    t.settle()?;
    assert_eq!(t.lifecycle(&nested)?["stage"], "releasing");
    assert_eq!(t.lifecycle(&g)?["stage"], "closing");
    assert_eq!(t.lifecycle(&permanent)?["stage"], "ready");
    environment::cleanup(&t.store, &t.task(&parent)?)?;
    t.settle()?;
    assert_eq!(t.lifecycle(&g)?["stage"], "closing");
    // 宿主完成子群物理清理后的状态。物理步骤单独走运行时测试。
    t.store.write(|db| {
        db.execute("UPDATE groups SET status='released' WHERE id=?", [&nested])?;
        db.execute(
            "UPDATE group_lifecycle SET stage='released' WHERE group_id=?",
            [&nested],
        )?;
        Ok(())
    })?;
    t.settle()?;
    let close = t.lifecycle(&g)?;
    assert_eq!(close["stage"], "releasing");
    assert_eq!(t.lifecycle(&permanent)?["steward"], "core");
    let retained = parsed(field(&close, "retention"));
    assert_eq!(retained[0]["artifact"], artifact);
    assert_eq!(retained[0]["tool"], true);
    assert_eq!(
        environment::digest(std::path::Path::new(field(&retained[0], "path")))?,
        retained[0]["hash"]
    );
    t.store.read(|db|{
        let history=query(db,"SELECT kind FROM events WHERE group_id=? AND kind IN ('resources.cleaned','group.delivered','group.retained','group.releasing') ORDER BY seq",[&g])?;
        assert_eq!(history.iter().map(|v|field(v,"kind")).collect::<Vec<_>>(),["resources.cleaned","group.delivered","group.retained","group.releasing"]);
        assert_eq!(one(db,"SELECT creator FROM groups WHERE id=?",[&permanent])?["creator"],g);
        Ok(())
    })?;
    assert!(
        t.invoke(&core, "e0_group_config", json!({"group":permanent}))
            .is_ok()
    );
    let note = t.store.read(|db| {
        one(
            db,
            "SELECT id,target_job FROM handoffs WHERE sender=? AND kind='group_retention'",
            [&g],
        )
    })?;
    assert_eq!(note["target_job"], "");
    let lookup = json!({"kind":"handoff","id":note["id"]});
    assert!(t.invoke(&core, "e0_record_read", lookup.clone()).is_err());
    t.store.write(|db| {
        db.execute("UPDATE groups SET status='released' WHERE id=?", [&g])?;
        db.execute(
            "UPDATE group_lifecycle SET stage='released' WHERE group_id=?",
            [&g],
        )?;
        Ok(())
    })?;
    let other = t.goal()?;
    assert!(!field(&other, "context").contains("group_retention"));
    assert!(t.invoke(&other, "e0_record_read", lookup.clone()).is_err());
    let received = t.invoke(&core, "e0_record_read", lookup)?;
    let tool = parsed(field(&received, "text"))["artifacts"][0].clone();
    assert_eq!(tool["artifact"], artifact);
    assert!(field(&tool, "tool_path").ends_with(&format!("core/tools/{artifact}/提取.awk")));
    t.settle()?;
    t.store.read(|db| {
        assert_eq!(
            one(
                db,
                "SELECT count(*) n FROM handoffs WHERE sender=? AND kind='group_retention'",
                [&g]
            )?["n"],
            1
        );
        Ok(())
    })?;
    Ok(())
}

#[test]
fn stopped_nested_work_and_unknown_results_never_replay_a_native_action() -> Result<()> {
    let t = Team::new()?;
    let core = t.goal()?;
    t.plan(&core, &["证据", "嵌套"])?;
    let g = t.group(&core, "证据", true)?;
    t.prepare(&g)?;
    let outer = t.receive(&t.assign(&core, &g)?)?;
    let h = t.group(&outer, "嵌套", true)?;
    t.prepare(&h)?;
    let inner = t.receive(&t.assign(&outer, &h)?)?;
    t.store
        .write(|db| control::stop(db, field(&core, "id"), "停止整项工作"))?;
    t.settle()?;
    for item in [&inner, &outer, &core] {
        assert_eq!(t.task(item)?["state"], "stopped");
        assert!(
            t.invoke(item, "e0_plan_submit", json!({"text":"停下后不能再推进"}))
                .is_err()
        );
        assert!(t.start(field(item, "id"), "group_result").is_err());
    }
    let input = t
        .store
        .write(|db| ingress::send(db, &json!({"text":"再次核对","goal_id":core["goal_id"]})))?;
    let next = t.start(field(&input, "task_id"), "human")?;
    assert!(t.assign(&next, &g).is_err(), "临时群不能沿用到下一件事");
    let fresh = t.group(&next, "重新核对", true)?;
    t.prepare(&fresh)?;
    let delegated = t.receive(&t.assign(&next, &fresh)?)?;
    assert!(!t.finish(&next, "等待")?);
    t.store
        .write(|db| queue::unknown(db, field(&delegated, "job_id"), "外部执行结果待核对"))?;
    t.settle()?;
    let resumed = t.start(field(&next, "id"), "group_result")?;
    assert!(field(&resumed, "context").contains("unknown"));
    assert!(t.start(field(&delegated, "id"), "group_delegate").is_err());
    assert!(t.start(field(&next, "id"), "group_result").is_err());
    Ok(())
}

#[test]
fn stopping_work_ends_lost_contact_tasks_and_dissolves_their_temporary_group() -> Result<()> {
    let t = Team::new()?;
    let core = t.goal()?;
    t.plan(&core, &["核对"])?;
    let g = t.group(&core, "核对", true)?;
    t.prepare(&g)?;
    let delegated = t.receive(&t.assign(&core, &g)?)?;
    t.store.write(|db| {
        // 12 月 30 日以前的任务没有清单工作树，失联后也要能停。
        db.execute(
            "UPDATE tasks SET worktree='' WHERE id=?",
            [field(&delegated, "id")],
        )?;
        queue::unknown(db, field(&delegated, "job_id"), "外部执行结果待核对")
    })?;
    t.settle()?;
    assert_eq!(t.task(&delegated)?["state"], "unknown");
    t.store
        .write(|db| control::stop(db, field(&core, "id"), "本人终止"))?;
    t.settle()?;
    assert_eq!(t.task(&delegated)?["state"], "stopped");
    assert_eq!(t.lifecycle(&g)?["stage"], "closing");
    // 宿主收回停下任务的资源后，群进入解散。
    environment::cleanup(&t.store, &t.task(&delegated)?)?;
    t.settle()?;
    let group = t.lifecycle(&g)?;
    assert_eq!(
        group["stage"], "releasing",
        "停下的临时群仍在画布上：{group}"
    );
    Ok(())
}

#[test]
fn internal_direct_messages_never_publish_followup_feedback_to_a_human() -> Result<()> {
    let t = Team::new()?;
    let core = t.goal()?;
    t.plan(&core, &["独立核对", "查证意见"])?;
    let g = t.group(&core, "独立群", false)?;
    t.prepare(&g)?;
    let other = t.receive(&t.assign(&core, &g)?)?;
    let m = t.invoke(
        &other,
        "e0_group_message",
        json!({"group":"core","text":"只交给核心群的意见"}),
    )?;
    let task = t.store.read(|db| {
        one(
            db,
            "SELECT task_id FROM jobs WHERE id=?",
            [field(&m, "target_job")],
        )
    })?;
    let coordinator = t.start(field(&task, "task_id"), "group_message")?;
    assert!(field(&coordinator, "context").contains("只交给核心群的意见"));
    assert_eq!(
        t.invoke(
            &coordinator,
            "e0_record_read",
            json!({"kind":"message","id":m["id"]})
        )?["text"],
        "只交给核心群的意见"
    );
    // 直接消息没有清单项的执行权。检查反馈仍须只回给发起成员。
    let item = t.item(&core, "")?;
    assert!(
        t.invoke(
            &coordinator,
            "e0_task_delegate",
            json!({"item_id":item,"member":"re-1","text":"查证内部意见"})
        )
        .is_err()
    );
    t.invoke(&coordinator, "e0_check_request", json!({"text":"复查"}))?;
    assert!(!t.finish(&coordinator, "内部回复")?);
    let reviewer = t.start(field(&coordinator, "id"), "check")?;
    assert!(
        t.invoke(
            &reviewer,
            "e0_record_read",
            json!({"kind":"message","id":m["id"]})
        )
        .is_err()
    );
    assert!(!t.finish(&reviewer, "交回检查意见")?);
    let feedback = t.start(field(&coordinator, "id"), "feedback")?;
    assert!(!t.finish(&feedback, "核对完毕")?);
    t.store.read(|db| {
        assert_eq!(
            one(db, "SELECT count(*) n FROM messages WHERE role='core'", [])?["n"],
            0
        );
        Ok(())
    })
}

#[test]
fn split_transfer_and_merge_follow_the_same_evidence_and_keep_unresolved_actions() -> Result<()> {
    let t = Team::new()?;
    let core = t.goal()?;
    t.plan(&core, &["整理原件"])?;
    let first = t.group(&core, "调查", false)?;
    t.prepare(&first)?;
    let file = environment::candidate(&t.store.root, &t.task(&core)?).join("原始.txt");
    fs::write(&file, "授权交接材料")?;
    let asset = t.invoke(
        &core,
        "e0_result_submit",
        json!({"text":"准备材料","path":"原始.txt","evidence":"快照"}),
    )?;
    let request = "交付对账差异清单，金额按分换算，附来源行号";
    let d = t.invoke(
        &core,
        "e0_task_delegate",
        json!({"item_id":t.item(&core,&first)?,"group":first,"rev":1,"text":request,"materials":[asset["artifact"]]}),
    )?;
    let mut owner = t.receive(&d)?;
    let mut unresolved = Vec::new();
    for mode in ["split", "transfer", "merge"] {
        let next = t.group(&core, "承接", false)?;
        t.prepare(&next)?;
        let pending=t.store.write(|db|{
            let mut data=json!({"attempt_id":owner["attempt_id"],"stage":"started","action_id":"pending","item":{"type":"commandExecution"}});
            let id=db::event(db,"receipt",field(&owner,"id"),field(&owner,"worker"),data.clone())?;
            data["action_id"]=json!("settled");
            db::event(db,"receipt",field(&owner,"id"),field(&owner,"worker"),data.clone())?;
            data["stage"]=json!("completed");
            db::event(db,"receipt",field(&owner,"id"),field(&owner,"worker"),data)?;
            Ok(id)
        })?;
        let reason = format!("按 {mode} 重组，保留材料交叉核对");
        let assignment = t.invoke(
            &core,
            "e0_group_handoff",
            json!({"group":next,"task":owner["id"],"mode":mode,"reason":reason,"rev":1}),
        )?;
        owner = t.receive(&assignment)?;
        let context = field(&owner, "context");
        assert_eq!(context.matches(request).count(), 1, "{mode} 未交付委派原文");
        assert!(context.contains(&reason));
        assert!(!context.contains(&format!("核对委派 {}", field(&d, "id"))));
        assert!(!context.contains("仅核心群可见的私人委托"));
        assert!(field(&owner, "context").contains(field(&asset, "artifact")));
        unresolved.push(pending);
        let actions = owner["accept"]["pending_actions"].as_array().unwrap();
        assert_eq!(actions.len(), unresolved.len());
        for (action, expected) in actions.iter().zip(&unresolved) {
            assert_eq!(action["id"], *expected);
        }
        assert_eq!(owner["accept"]["continuing"][0]["id"], d["id"]);
        t.store.read(|db|{
            let current=one(db,"SELECT materials FROM group_delegations WHERE id=?",[field(&assignment,"id")])?;
            let list=parsed(field(&current,"materials"));
            assert_eq!(list.as_array().unwrap().len(),1);
            assert_eq!(list[0]["hash"],db::sha("授权交接材料"));
            let sent=one(db,"SELECT member_id FROM events WHERE kind='group.message' AND json_extract(data,'$.message_id')=?",[field(&assignment,"message_id")])?;
            assert_eq!(sent["member_id"],"co-1");
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
fn revised_goal_rejects_old_handoff_without_revoking_current_owner() -> Result<()> {
    let t = Team::new()?;
    let core = t.goal()?;
    let first = t.group(&core, "原执行群", false)?;
    let next = t.group(&core, "接收群", false)?;
    t.prepare(&first)?;
    t.prepare(&next)?;
    let owner = t.receive(&t.assign(&core, &first)?)?;
    let input =
        json!({"task":owner["id"],"rev":1,"mode":"transfer","reason":"复测差异","group":next});
    let outgoing = t.invoke(&core, "e0_group_handoff", input.clone())?;
    let prior = t.start(field(&outgoing, "target_task"), "group_handoff")?;
    t.store.write(|db| {
        control::apply(
            db,
            &t.store.root,
            &json!({"id":core["goal_id"],"action":"goal","text":"仅核对原始行号","rev":1}),
        )?;
        Ok(())
    })?;
    let claim = json!({"delegation":outgoing["id"],"rev":outgoing["rev"]});
    assert!(t.invoke(&prior, "e0_task_claim", claim.clone()).is_err());
    let receiving = t.start(field(&outgoing, "target_task"), "reconsider")?;
    assert!(t.invoke(&receiving, "e0_task_claim", claim).is_err());
    let current = t.start(field(&core, "id"), "reconsider")?;
    assert!(t.invoke(&current, "e0_group_handoff", input).is_err());
    assert_eq!(t.task(&owner)?["state"], "queued");
    assert_eq!(t.task(&owner)?["goal_rev"], 2);
    assert!(!t.finish(&receiving, "旧交接依据已变更")?);
    t.settle()?;
    let fresh = t.invoke(
        &current,
        "e0_group_handoff",
        json!({"task":owner["id"],"rev":2,
        "mode":"transfer","reason":"按当前目标复核原始行号","group":next}),
    )?;
    let recipient = t.receive(&fresh)?;
    let context = field(&recipient, "context");
    assert!(context.contains("按当前目标复核原始行号"));
    assert!(context.contains("历史委派"));
    assert!(!context.contains("仅核心群可见的私人委托"));
    assert_eq!(t.task(&recipient)?["goal_rev"], 2);
    assert_eq!(t.task(&owner)?["state"], "stopped");
    Ok(())
}

// 生产构建不接受测试二进制覆盖，因此只在调试构建下启动隔离服务。
#[cfg(debug_assertions)]
#[test]
fn isolated_app_server_receives_only_transferred_bytes_and_releases_real_group_resources()
-> Result<()> {
    use anyhow::ensure;
    use e0d::ipc;
    use rusqlite::{Connection, OpenFlags};
    use std::{
        io::BufReader,
        os::unix::net::UnixStream,
        path::Path,
        process::{Child, Command, Stdio},
        thread,
        time::{Duration, Instant},
    };

    struct Service(Child);
    impl Drop for Service {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let tmp = tempfile::Builder::new()
        .prefix("e0-group-")
        .tempdir_in(option_env!("E0_REPLAY_TMP").unwrap_or("/tmp"))?;
    let home = tmp.path().canonicalize()?;
    let root = home.join("test");
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    fs::create_dir(home.join("codex"))?;
    let mut service = Service(
        Command::new(env!("CARGO_BIN_EXE_e0d"))
            .args(["serve", "--data"])
            .arg(&root)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").context("缺少工具路径")?)
            .env("HOME", &home)
            .env("TMPDIR", &home)
            .env("CODEX_HOME", home.join("codex"))
            .env("E0_CODEX_BIN", fixtures.join("codex.cjs"))
            .env("E0_FIXTURE_MODULE", fixtures.join("group.cjs"))
            .stdin(Stdio::null())
            .spawn()?,
    );
    let rpc = |name: &str, args: Value| -> Result<Value> {
        let info: Value = serde_json::from_slice(&fs::read(root.join("instance.json"))?)?;
        let mut socket = UnixStream::connect(root.join("e0.sock"))?;
        socket.set_read_timeout(Some(Duration::from_secs(10)))?;
        let mut reader = BufReader::new(socket.try_clone()?);
        ipc::send(&mut socket, &json!({"id":1,"method":"hello","params":info}))?;
        ensure!(
            ipc::receive(&mut reader)?.context("握手被中断")?["result"] == info,
            "服务实例不符"
        );
        ipc::send(&mut socket, &json!({"id":2,"method":name,"params":args}))?;
        let answer = ipc::receive(&mut reader)?.context("没有本机应答")?;
        ensure!(answer.get("error").is_none(), "本机操作失败 {answer}");
        Ok(answer["result"].clone())
    };
    let deadline = Instant::now() + Duration::from_secs(30);
    while rpc("status", json!({})).is_err() {
        ensure!(
            service.0.try_wait()?.is_none() && Instant::now() < deadline,
            "隔离宿主没有启动"
        );
        thread::sleep(Duration::from_millis(40));
    }
    let response = rpc(
        "message.send",
        json!({"request_id":"test","text":"核心群私信，请完成交接","goal_id":"","media":[]}),
    )?;
    let task = field(&response, "task_id");
    let db = Connection::open_with_flags(root.join("e0.sqlite"), OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let result = loop {
        let state = one(
            &db,
            "SELECT t.state,t.progress,l.stage,l.group_id,l.retention FROM tasks t
            LEFT JOIN group_lifecycle l ON l.task_id=t.id WHERE t.id=?",
            [task],
        )?;
        if state["state"] == "done" && state["stage"] == "released" {
            break state;
        }
        if Instant::now() > deadline
            || matches!(field(&state, "state"), "failed" | "unknown" | "stopped")
        {
            let history = query(&db, "SELECT kind,state,result FROM jobs ORDER BY rowid", [])?;
            let failure = query(
                &db,
                "SELECT kind,data FROM events WHERE kind IN ('group.io_failed','turn.failed','turn.unknown')",
                [],
            )?;
            anyhow::bail!("端到端状态 {state}，队列 {history:?}，故障 {failure:?}");
        }
        thread::sleep(Duration::from_millis(50));
    };
    let group = field(&result, "group_id");
    let retained = parsed(field(&result, "retention"));
    let tool = field(&retained[0], "artifact");
    assert_eq!(
        fs::read_to_string(root.join("work/core/tools").join(tool).join("筛选.awk"))?,
        "{print $1}"
    );
    for folder in ["work", "notes", "native/codex", "groups"] {
        assert!(
            !root.join(folder).join(group).try_exists()?,
            "遗留目录 {folder}"
        );
    }
    assert_eq!(
        one(
            &db,
            "SELECT count(*) n FROM sessions s JOIN members m ON s.member_id=m.id WHERE m.group_id=?",
            [group]
        )?["n"],
        0
    );
    assert_eq!(
        one(
            &db,
            "SELECT count(*) n FROM events WHERE kind='group.released' AND group_id=? AND json_extract(data,'$.verified')=1 AND json_extract(data,'$.bytes')>0",
            [group]
        )?["n"],
        1
    );
    let answers = query(&db, "SELECT text FROM messages WHERE role='core'", [])?;
    assert_eq!(answers.len(), 1);
    assert_eq!(answers[0]["text"], "已核对接收的工具文件");
    let group_view = rpc(
        "view.read",
        json!({"scope":"monitor","kind":"group","group_id":group}),
    )?;
    assert_eq!(group_view["group"]["id"], group);
    rpc("shutdown", json!({}))?;
    ensure!(service.0.wait()?.success(), "隔离宿主结束异常");
    Ok(())
}

#[test]
fn delegate_from_general_conversation_creates_one_versioned_goal() -> Result<()> {
    let team = Team::new()?;
    let receipt = team
        .store
        .write(|db| ingress::send(db, &json!({"text":"独立检查结果，保留结论"})))?;
    let job = team.start(field(&receipt, "task_id"), "human")?;
    team.plan(&job, &["检查", "交叉验证"])?;
    let group = team.group(&job, "检查组", true)?;
    team.prepare(&group)?;
    team.group(&job, "第二组", true)?;
    team.assign(&job, &group)?;
    team.store.read(|db|{
        let rows=query(db,"SELECT g.id,g.goal,m.text,m.goal_id,r.rev,r.message_id FROM goals g JOIN messages m ON m.id=g.origin_id JOIN revisions r ON r.goal_id=g.id WHERE r.kind='goal'",[])?;
        assert_eq!(rows.len(),1);
        assert_eq!(rows[0]["goal"],rows[0]["text"]);
        assert_eq!(rows[0]["goal_id"],"");
        assert_eq!(rows[0]["rev"],1);
        assert_eq!(rows[0]["message_id"],receipt["message_id"]);
        assert_eq!(one(db,"SELECT count(*) n FROM tasks WHERE goal_id=? AND goal_rev=1",[field(&rows[0],"id")])?["n"],2);
        Ok(())
    })
}

#[test]
fn service_only_receives_validated_signals_and_never_gets_target_material() -> Result<()> {
    let t = Team::new()?;
    let j = t.goal()?;
    let spec = json!({"name":"有限使命","mission":"复核","work_scope":"核对材料","exit_when":"交付核对记录"});
    let mut long = spec.clone();
    long["temporary"] = false.into();
    assert!(t.invoke(&j, "e0_group_create", long).is_err());
    t.plan(&j, &["有限使命", "核对服务范围"])?;
    let mut spec = spec;
    spec["item_id"] = t.item(&j, "")?;
    let temp = t.invoke(&j, "e0_group_create", spec)?;
    let service = t.invoke(
        &j,
        "e0_group_create",
        json!({"kind":"service","signal":"timeout"}),
    )?;
    assert!(
        t.invoke(
            &j,
            "e0_group_create",
            json!({"kind":"service","signal":"timeout","mission":"原始材料"})
        )
        .is_err()
    );
    assert!(t.assign(&j, "problems").is_err());
    assert!(t.assign(&j, field(&service, "id")).is_err());
    let receipt=t.store.write(|db|db::event(db,"receipt",field(&j,"id"),"co-1",json!({"stage":"completed","item":{"type":"commandExecution","exitCode":124,"aggregatedOutput":"禁止传递原件"}})))?;
    let signal = json!({"code":"timeout","receipt":receipt,"metric":1,"reproduce":"command"});
    for key in ["text", "reproduce", "receipt", "metric", "code"] {
        let mut bad = signal.clone();
        bad[key] = "禁止传递原件".into();
        assert!(t.invoke(&j, "problem.report", bad).is_err());
    }
    let first = t.invoke(&j, "problem.report", signal.clone())?;
    assert_eq!(first, t.invoke(&j, "e0_problem_report", signal)?);
    t.store.write(|db| {
        assert_eq!(
            one(
                db,
                "SELECT temporary FROM groups WHERE id=?",
                [field(&temp, "id")]
            )?["temporary"],
            1
        );
        assert!(ensemble::tools(db, "problems-co")?.is_empty());
        assert!(ensemble::scope(db, field(&j, "goal_id"), "problems").is_err());
        db.execute(
            "UPDATE tasks SET group_id='problems',member_id='problems-co' WHERE id=?",
            [field(&j, "id")],
        )?;
        db.execute(
            "UPDATE jobs SET member_id='problems-co' WHERE id=?",
            [field(&j, "job_id")],
        )?;
        assert!(ensemble::context(db, field(&j, "job_id")).is_err());
        Ok(())
    })?;
    for op in ["e0_record_read", "e0_board_read", "e0_memory_read"] {
        assert!(t.invoke(&j, op, json!({"id":receipt})).is_err());
    }
    t.store.read(|db| {
        assert_eq!(
            one(db, "SELECT count(*) n FROM problem_signals", [])?["n"],
            1
        );
        assert_eq!(
            one(
                db,
                "SELECT count(*) n FROM problems WHERE state='collecting' AND goal_id=''",
                []
            )?["n"],
            1
        );
        let inbox = query(
            db,
            "SELECT data FROM events WHERE kind='problem.received'",
            [],
        )?;
        assert_eq!(inbox.len(), 1);
        assert!(!json!(inbox).to_string().contains("禁止传递原件"));
        Ok(())
    })?;
    t.store.write(|db|{
        let other=ingress::new_task(db,"","human","","另一件事")?;
        db::event(db,"receipt",&other,"co-1",json!({"stage":"completed","item":{"type":"commandExecution","exitCode":124,"aggregatedOutput":"禁止传递原件"}}))?;
        assert_eq!(one(db,"SELECT count(*) n FROM problems WHERE state='open' AND goal_id='e0-self'",[])?["n"],1);
        assert_eq!(one(db,"SELECT count(*) n FROM events WHERE kind='problem.received' AND data LIKE '%禁止传递原件%'",[])?["n"],0);
        Ok(())
    })
}

#[test]
fn automatic_problem_sources_are_distinct_and_ranked() -> Result<()> {
    let t = Team::new()?;
    let j = t.goal()?;
    t.store.write(|db| {
        for (kind, data) in [
            (
                "receipt",
                json!({"stage":"completed","item":{"exitCode":1}}),
            ),
            (
                "receipt",
                json!({"stage":"completed","item":{"exitCode":1}}),
            ),
            ("human.linked", json!({"category":"team_error"})),
            ("failed", json!({"code":"timeout"})),
            ("usage", json!({"usage":{"delta":{"totalTokens":150000}}})),
        ] {
            db::event(db, kind, field(&j, "id"), "co-1", data)?;
        }
        let rows = query(
            db,
            "SELECT code,frequency,priority FROM problems ORDER BY priority DESC",
            [],
        )?;
        // 同一任务的重试只累计原失败次数，不再额外生成一份重复失败问题。
        assert_eq!(rows.len(), 4);
        assert_eq!(
            one(
                db,
                "SELECT count(*) n FROM problems WHERE state='collecting'",
                []
            )?["n"],
            4
        );
        assert_eq!(rows[0]["code"], "human_correction");
        assert_eq!(rows.last().unwrap()["code"], "usage_spike");
        assert_eq!(
            one(
                db,
                "SELECT frequency FROM problems WHERE code='receipt_failed'",
                []
            )?["frequency"],
            2
        );
        Ok(())
    })
}

#[test]
fn coordinators_share_the_overview_but_receive_only_their_goals() -> Result<()> {
    let t = Team::new()?;
    let a = t.goal()?;
    let goal = &a["goal_id"];
    let ask = |g: &Value| {
        t.store
            .write(|db| ingress::send(db, &json!({"goal_id":g,"text":"请报告当前进度"})))
    };
    let queued = ask(goal)?;
    let promise = t.invoke(
        &a,
        "e0_commitment",
        json!({"text":"仅甲的承诺","due_at":db::now()+60000}),
    )?;
    let second = t.invoke(
        &a,
        "e0_member_add",
        json!({"role":"co","name":"甲的协调者"}),
    )?;
    assert_eq!(second["id"], "co-2");
    assert!(second["checker"].as_str().unwrap().starts_with("ch-"));
    assert!(t.finish(&a, "已分管")?);
    let work = t.start(field(&queued, "task_id"), "human")?;
    assert_eq!(work["worker"], "co-2");
    t.invoke(
        &work,
        "e0_task_delegate",
        json!({"item_id":t.item(&work,"")?,"member":"re-1","text":"复核甲的进度"}),
    )?;
    assert!(!t.finish(&work, "已委派")?);
    let research = t.start(field(&work, "id"), "delegate")?;
    assert!(!t.finish(&research, "甲的独立复核结果")?);
    let returned = t.start(field(&work, "id"), "work_result")?;
    assert_eq!(returned["worker"], "co-2");
    assert!(field(&returned, "context").contains("甲的独立复核结果"));
    assert!(t.finish(&returned, "甲的独立复核结果")?);
    let b = t.goal()?;
    assert_eq!(b["worker"], "co-1");
    assert!(!field(&b, "context").contains("甲的独立复核结果"));
    assert!(
        t.invoke(&b, "e0_commitment", json!({"id":promise["id"]}))
            .is_err()
    );
    t.invoke(&b, "e0_goal_assign", json!({"member":"co-2"}))?;
    assert!(t.finish(&b, "已调整")?);
    let other = t.start(field(&ask(&b["goal_id"])?, "task_id"), "human")?;
    assert_eq!(other["worker"], "co-2");
    assert!(!field(&other, "context").contains("甲的独立复核结果"));
    assert!(
        t.invoke(
            &other,
            "e0_record_read",
            json!({"kind":"message","id":queued["message_id"]})
        )
        .is_err()
    );
    t.store.write(|db|{
        db.execute("INSERT INTO follows(id,goal_id,kind,text,provider,created_at) VALUES('p',?,'preference','甲的偏好','codex',1)",[field(&a,"goal_id")])?;
        let sa=e0d::goals::state(db,field(&a,"goal_id"))?;
        let sb=e0d::goals::state(db,field(&b,"goal_id"))?;
        assert!(sa["overview"].as_array().unwrap().len()>=2);
        assert_eq!(sa["preferences"][0]["text"],"甲的偏好");
        assert_eq!(sa["commitments"][0]["id"],promise["id"]);
        assert_eq!(sb["commitments"],json!([]));
        assert_eq!(sb["preferences"],json!([]));
        assert_eq!(sb["progress"][0]["id"],other["id"]);
        Ok(())
    })?;
    t.finish(&other, "乙已收到")?;
    let back = t.start(field(&ask(goal)?, "task_id"), "human")?;
    assert_eq!(back["worker"], "co-2");
    assert!(
        !field(&back, "context").contains("甲的独立复核结果"),
        "已交回的结果不重复投递"
    );
    t.invoke(&back, "e0_commitment", json!({"id":promise["id"]}))?;
    t.finish(&back, "甲已收到")?;
    let general = t.start(field(&ask(&json!(""))?, "task_id"), "human")?;
    assert_eq!(general["worker"], "co-1");
    assert!(
        t.invoke(&general, "e0_member_add", json!({"role":"co"}))
            .is_err()
    );
    Ok(())
}

#[test]
fn core_proposes_its_own_text_and_reduced_checks_without_stopping_work() -> Result<()> {
    let t = Team::new()?;
    let core = t.goal()?;
    for member in ["", "co-1"] {
        let request = if member.is_empty() {
            json!({"group":"core"})
        } else {
            json!({"group":"core","member":member})
        };
        let before = t.invoke(&core, "e0_group_config", request.clone())?;
        let mut update = request.clone();
        update["rev"] = before["rev"].clone();
        update["text"] = json!(format!("{}\n新规范。", field(&before, "text")));
        update["reason"] = json!("增加交接说明");
        let edit = t.invoke(&core, "e0_group_config", update)?;
        assert_eq!(edit["pending"], true);
        assert_eq!(
            t.invoke(&core, "e0_group_config", request)?["text"],
            before["text"]
        );
    }
    assert!(t.finish(&core, "等候确认，先交付其余工作")?);
    let another = t
        .store
        .write(|db| ingress::send(db, &json!({"text":"继续普通工作"})))?;
    let work = t.start(field(&another, "task_id"), "human")?;
    assert!(t.finish(&work, "普通工作完成")?);
    let pending = t.store.read(|db| {
        one(
            db,
            "SELECT count(*) n FROM proposals WHERE state='pending'",
            [],
        )
    })?;
    assert_eq!(pending["n"], 2);
    Ok(())
}
