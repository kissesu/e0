use anyhow::Result;
use e0d::{control, db::*, ensemble, follow, ingress, queue, view};
use rusqlite::params;
use serde_json::{Value, json};

fn setup() -> Result<(tempfile::TempDir, Store)> {
    let tmp = tempfile::Builder::new().prefix("e0-view-").tempdir()?;
    let store = Store::create(tmp.path())?;
    store.write(|db| ensemble::init(db, &store.root))?;
    Ok((tmp, store))
}
fn inspect(s: &Store, args: Value) -> Result<Value> {
    s.read(|db| view::read(db, &args))
}

#[test]
fn read_only_snapshot_is_consistent_and_empty_by_default() -> Result<()> {
    let (_tmp, s) = setup()?;
    let before = inspect(&s, json!({}))?;
    assert_eq!(before["dataset"], s.dataset);
    assert_eq!(
        before["default_grant"],
        json!({"roots":[],"overage":false,"network":false})
    );
    assert_eq!(
        before["model"],
        json!({"provider":"codex","model":"","effort":"low","rev":1})
    );
    let members = before["members"].as_array().unwrap();
    assert_eq!(members.len(), 7);
    assert_eq!(members[4]["target"], "co-1");
    assert_eq!(members[6]["target"], "en-1");
    assert!(members.iter().all(|m| m["status"] == "可接手"));
    for k in [
        "messages",
        "artifacts",
        "tasks",
        "handoffs",
        "projects",
        "revisions",
        "decisions",
        "follows",
        "notices",
    ] {
        assert_eq!(before[k], json!([]));
    }
    s.write(|db| {
        ingress::send(db, &json!({"request_id":"a","text":"尚未提交"}))?;
        assert_eq!(inspect(&s, json!({}))?, before);
        Ok(())
    })?;
    let after = inspect(&s, json!({}))?;
    assert!(after["cursor"].as_i64() > before["cursor"].as_i64());
    assert_eq!(after["messages"][0]["text"], "尚未提交");
    assert_eq!(after["tasks"][0]["status"], "已收件");
    assert_eq!(after["tasks"][0]["member_id"], "");
    assert_eq!(inspect(&s, json!({}))?, after);
    Ok(())
}

#[test]
fn scoped_pagination_literal_search_and_media_keep_original_order() -> Result<()> {
    let (_tmp, s) = setup()?;
    let project=s.write(|db|{
        let mut source=json!({});
        for n in 0..65 {
            let text=format!("材料_{n:02}");
            source=ingress::send(db,&json!({"text":text,"request_id":n.to_string(),"intent":"work"}))?;
        }
        db.execute("UPDATE messages SET at=at-120000 WHERE id=?", [field(&source,"message_id")])?;
        let p=control::create_project(db,field(&source,"task_id"),"co-1","校对","核对材料")?;
        let a=ingress::stage(db,&json!({"type":"image/png","name":"正文.PNG","data":
            "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII="}))?;
        let b=ingress::stage(db,&json!({"type":"audio/mp3","name":"音频.mp3","data":"SUQzAA=="}))?;
        ingress::send(db,&json!({"project_id":p,"media":[b["id"],a["id"]],"request_id":"files","text":"资料 5%" }))?;
        Ok(p)
    })?;
    let latest = inspect(&s, json!({"project_id":""}))?;
    let rows = latest["messages"].as_array().unwrap();
    assert_eq!(rows.len(), 60);
    assert_eq!(rows[0]["text"], "材料_05");
    assert_eq!(rows[59]["text"], "材料_64");
    assert_eq!(latest["has_more"], true);
    let early = inspect(&s, json!({"before":rows[0]["seq"]}))?;
    assert_eq!(early["messages"].as_array().unwrap().len(), 5);
    assert_eq!(rows[0]["previous_seq"], early["messages"][4]["seq"]);
    assert_eq!(early["has_more"], false);
    let target = &early["messages"][2]["id"];
    let found = inspect(&s, json!({"message_id":target}))?;
    assert_eq!(
        found["messages"].as_array().unwrap().last().unwrap()["id"],
        *target
    );
    assert!(inspect(&s, json!({"project_id":project,"message_id":target})).is_err());
    assert!(inspect(&s, json!({"before":0})).is_err());
    assert!(inspect(&s, json!({"project_id":"不存在"})).is_err());
    for keyword in ["%", "正文.png", "资料 5"] {
        let all = inspect(&s, json!({"query":keyword}))?;
        let results = all["messages"].as_array().unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0]["media"][0]["name"], "音频.mp3");
        assert_eq!(results[0]["media"][1]["name"], "正文.PNG");
        assert!(results[0]["media"][0].get("data").is_none());
        assert_eq!(
            inspect(&s, json!({"query":keyword,"project_id":""}))?["messages"],
            json!([])
        );
    }
    let within = inspect(&s, json!({"project_id":project}))?;
    assert_eq!(within["messages"].as_array().unwrap().len(), 1);
    assert_eq!(within["projects"][0]["origin"], "材料_64");
    assert_eq!(within["projects"][0]["origin_at"], rows[59]["created_at"]);
    assert_ne!(
        within["projects"][0]["origin_at"],
        within["projects"][0]["created_at"]
    );
    assert_eq!(within["projects"][0]["member_count"], 7);
    assert_eq!(within["projects"][0]["group_count"], 1);
    assert_eq!(within["projects"][0]["grant"], within["default_grant"]);
    assert_eq!(within["projects"][0]["intent"], "work");
    assert_eq!(within["revisions"].as_array().unwrap().len(), 2);
    Ok(())
}

#[test]
fn distinguish_claim_progress_and_receipts_without_leaking_model_context() -> Result<()> {
    let (_tmp, s) = setup()?;
    let (task, job, attempt) = s.write(|db| {
        let accepted = ingress::send(db, &json!({"text":"核对原件","request_id":"claim"}))?;
        let task = field(&accepted, "task_id");
        let job: String =
            db.query_row("SELECT id FROM jobs WHERE task_id=?", [task], |r| r.get(0))?;
        let row = queue::claim(db, &job, false)?;
        Ok((task.to_owned(), job, field(&row, "attempt_id").to_owned()))
    })?;
    let claimed = inspect(&s, json!({}))?;
    assert_eq!(claimed["tasks"][0]["status"], "已接手");
    assert_eq!(claimed["tasks"][0]["member_id"], "co-1");
    assert_eq!(claimed["members"][0]["status"], "工作中");
    let receipts = s.write(|db| {
        queue::begin(db, &job, &attempt)?;
        db.execute("UPDATE tasks SET progress='运行命令' WHERE id=?", [&task])?;
        db.execute(
            "UPDATE attempts SET session_id='隐藏会话',identity='隐藏身份' WHERE id=?",
            [&attempt],
        )?;
        db.execute("UPDATE jobs SET prompt='私有上下文' WHERE id=?", [&job])?;
        let mut receipts = Vec::new();
        for (stage, kind, who, late) in [
            ("started", "commandExecution", "co-1", false),
            ("completed", "reasoning", "co-1", false),
            ("completed", "commandExecution", "ch-1", false),
            ("completed", "mcpToolCall", "co-1", true),
            ("completed", "fileChange", "co-1", false),
            ("completed", "webSearch", "co-1", false),
            ("completed", "mcpToolCall", "co-1", false),
            ("completed", "commandExecution", "co-1", false),
        ] {
            receipts.push(event(
                db,
                "receipt",
                &task,
                who,
                json!({"stage":stage,"attempt_id":attempt,"action":"命令",
                "late":late,"item":{"type":kind,"output":"内部回执内容"}}),
            )?);
        }
        Ok(receipts)
    })?;
    assert_eq!(inspect(&s, json!({}))?["tasks"][0]["status"], "执行中");
    s.write(|db|{
        assert!(queue::returned(db,&job,&attempt,"答复")?);
        let msg=message(db,&task,"co-1","answer","答复",json!({}))?;
        db.execute("INSERT INTO artifacts(id,project_id,task_id,member_id,name,path,hash,created_at,status,message_id)
            VALUES('result','',?,'co-1','原件','不可下发的路径','摘要',?,'形成候选',?)",params![task,now(),msg])?;
        assert!(queue::delivered(db,&job,&attempt)?);
        Ok(())
    })?;
    let done = inspect(&s, json!({}))?;
    assert_eq!(done["tasks"][0]["status"], "已完成");
    assert_eq!(done["messages"][1]["member_id"], "co-1");
    assert_eq!(done["messages"][1]["artifact_id"], "result");
    assert_eq!(done["messages"][1]["receipt_count"], 4);
    assert_eq!(done["messages"][1]["receipts"], json!(&receipts[4..7]));
    for (index, id) in receipts.iter().enumerate() {
        let result = inspect(&s, json!({"query":id.to_lowercase()}))?;
        if index < 4 {
            assert_eq!(result["messages"], json!([]));
        } else {
            assert_eq!(result["messages"].as_array().unwrap().len(), 1);
            assert_eq!(result["messages"][0]["text"], "答复");
            assert_eq!(result["messages"][0]["receipts"][0], *id);
        }
    }
    assert_eq!(done["artifacts"][0]["file"], true);
    assert_eq!(done["members"][0]["status"], "可接手");
    for body in [
        "私有上下文",
        "内部回执内容",
        "隐藏身份",
        "隐藏会话",
        "不可下发的路径",
    ] {
        assert!(!done.to_string().contains(body));
    }
    Ok(())
}

#[test]
fn projection_filters_cards_notices_and_revoked_followups() -> Result<()> {
    let (_tmp, s) = setup()?;
    let (project,decision,follow_id)=s.write(|db|{
        let accepted=ingress::send(db,&json!({"text":"建立工作","request_id":"records"}))?;
        let task=field(&accepted,"task_id");
        let project=control::create_project(db,task,"co-1","工作","读取原文")?;
        control::understand(db,task,"co-1","对照人类原话")?;
        let decision=control::propose(db,task,"co-1",json!({"kind":"question","title":"检查哪一项？","text":"选择材料",
            "id":"伪造编号","status":"伪造状态","options":["第一项","第二项"],"extra":"不可见字段"}))?;
        control::propose(db,task,"co-1",json!({"kind":"idea","title":"试验","text":"新想法"}))?;
        message(db,task,"","reminder","已到期",json!({}))?;
        message(db,task,"","failure","需要核对",json!({}))?;
        let f=follow::create(db,task,"co-1",&json!({"kind":"reminder","due_at":now()+600_000,"repeat":120_000,"text":"复查"}))?;
        db.execute("UPDATE follows SET baseline='隐藏基线',observed='私有材料' WHERE id=?",[&f])?;
        Ok((project,decision,f))
    })?;
    let first = inspect(&s, json!({"project_id":project}))?;
    assert_eq!(first["follows"][0]["repeat"], "每 2 分钟");
    assert_eq!(first["notices"].as_array().unwrap().len(), 3);
    let d = first["decisions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["id"] == decision)
        .unwrap();
    assert_eq!(d["conversation_id"], "");
    assert_eq!(d["project_id"], project);
    assert_eq!(d["status"], "待人类决定");
    assert_eq!(d["options"][1], "第二项");
    for token in ["伪造状态", "不可见字段", "隐藏基线", "私有材料"] {
        assert!(!first.to_string().contains(token));
    }
    s.write(|db| {
        ingress::send(
            db,
            &json!({"text":"第一项","request_id":"reply","reply_to":d["message_id"]}),
        )?;
        follow::control(
            db,
            &json!({"action":"follow.revoke","id":follow_id,"rev":1}),
        )?;
        control::apply(db, &s.root, &json!({"action":"pause","id":project,"rev":1}))?;
        Ok(())
    })?;
    let second = inspect(&s, json!({"project_id":project}))?;
    assert_eq!(second["notices"].as_array().unwrap().len(), 2);
    assert_eq!(second["follows"], json!([]));
    assert_eq!(second["projects"][0]["status"], "人工暂停");
    Ok(())
}

#[test]
fn long_original_messages_remain_strings_and_secrets_do_not_reach_views() -> Result<()> {
    let (_tmp, s) = setup()?;
    let text = "原话".repeat(12000);
    let sensitive = "access_token=never_shown_12345";
    s.write(|db| {
        ingress::send(db, &json!({"request_id":"long","text":text}))?;
        ingress::send(db, &json!({"request_id":"sensitive","text":sensitive}))?;
        Ok(())
    })?;
    let snapshot = inspect(&s, json!({}))?;
    assert_eq!(snapshot["messages"][0]["text"], text);
    assert!(!snapshot.to_string().contains("never_shown"));
    s.read(|db| {
        assert_eq!(
            one(
                db,
                "SELECT text FROM messages ORDER BY seq DESC LIMIT 1",
                []
            )?["text"],
            sensitive
        );
        Ok(())
    })
}

#[test]
fn approval_keeps_proposed_and_effective_scope_separate() -> Result<()> {
    let (_tmp, s) = setup()?;
    let (project, key) = s.write(|db| {
        let file = ingress::stage(
            db,
            &json!({"type":"audio/mp3","name":"原始音频.mp3","data":"SUQzAA=="}),
        )?;
        let accepted = ingress::send(
            db,
            &json!({"media":[file["id"]],"request_id":"clip","text":""}),
        )?;
        let task = field(&accepted, "task_id");
        let project = control::create_project(db, task, "co-1", "项目", "处理音频")?;
        let proposal = control::propose(
            db,
            task,
            "co-1",
            json!({
                "kind":"proposal","title":"调整目标与授权","text":"联网处理",
                "goal":"发送并转写","grant":{"network":true,"overage":false,"roots":[]}
            }),
        )?;
        control::apply(
            db,
            &s.root,
            &json!({
                "action":"approve","id":proposal,"rev":1,"goal":"离线转写",
                "grant":{"network":false,"overage":false,"roots":[]}
            }),
        )?;
        Ok((project, proposal))
    })?;
    let v = inspect(&s, json!({"project_id":project}))?;
    assert_eq!(v["projects"][0]["origin_media"], "原始音频.mp3");
    assert_eq!(v["projects"][0]["goal"], "离线转写");
    assert_eq!(v["decisions"].as_array().unwrap().len(), 1);
    let d = &v["decisions"][0];
    assert_eq!(d["id"], key);
    assert_eq!(d["status"], "已批准");
    assert_eq!(d["conversation_id"], "");
    assert_eq!(d["goal"], "发送并转写");
    assert_eq!(d["approved_goal"], "离线转写");
    assert_eq!(d["grant"]["network"], true);
    assert_eq!(d["approved_grant"]["network"], false);
    let source = &v["revisions"][0];
    assert_eq!(source["kind"], "grant");
    assert_eq!(source["message_id"], d["message_id"]);
    assert_eq!(source["conversation_id"], "");
    assert_eq!(source["grant"], d["approved_grant"]);
    assert_eq!(v["notices"], json!([]));
    Ok(())
}
