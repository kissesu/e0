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
    assert_eq!(before["default_grant"], json!({"roots":[]}));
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
        "goals",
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
    let goal=s.write(|db|{
        let mut source=json!({});
        for n in 0..65 {
            let text=format!("材料_{n:02}");
            source=ingress::send(db,&json!({"text":text,"request_id":n.to_string(),"intent":"work"}))?;
        }
        db.execute("UPDATE messages SET at=at-120000 WHERE id=?", [field(&source,"message_id")])?;
        let p=control::create_goal(db,field(&source,"task_id"),"co-1","校对","核对材料")?;
        let a=ingress::stage(db,&json!({"type":"image/png","name":"正文.PNG","data":
            "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII="}))?;
        let b=ingress::stage(db,&json!({"type":"audio/mp3","name":"音频.mp3","data":"SUQzAA=="}))?;
        ingress::send(db,&json!({"goal_id":p,"media":[b["id"],a["id"]],"request_id":"files","text":"资料 5%" }))?;
        Ok(p)
    })?;
    let latest = inspect(&s, json!({"goal_id":""}))?;
    let card = inspect(&s, json!({"goal_id":"","detail_goal_id":goal}))?;
    assert_eq!(card["messages"], latest["messages"]);
    assert_eq!(card["goal_id"], "");
    assert_eq!(card["revisions"][0]["goal_id"], goal);
    assert!(inspect(&s, json!({"detail_goal_id":"不存在"})).is_err());
    assert!(inspect(&s, json!({"detail_goal_id":3})).is_err());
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
    assert!(inspect(&s, json!({"goal_id":goal,"message_id":target})).is_err());
    assert!(inspect(&s, json!({"before":0})).is_err());
    assert!(inspect(&s, json!({"goal_id":"不存在"})).is_err());
    let matches = inspect(&s, json!({"query":"材料_"}))?;
    assert_eq!(matches["message_count"], 65);
    assert_eq!(matches["messages"].as_array().unwrap().len(), 60);
    for keyword in ["%", "正文.png", "资料 5"] {
        let all = inspect(&s, json!({"query":keyword}))?;
        let results = all["messages"].as_array().unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0]["media"][0]["name"], "音频.mp3");
        assert_eq!(results[0]["media"][1]["name"], "正文.PNG");
        assert!(results[0]["media"][0].get("data").is_none());
        assert_eq!(
            inspect(&s, json!({"query":keyword,"goal_id":""}))?["messages"],
            json!([])
        );
    }
    let within = inspect(&s, json!({"goal_id":goal}))?;
    assert_eq!(within["messages"].as_array().unwrap().len(), 1);
    assert_eq!(within["goals"][0]["origin"], "材料_64");
    assert_eq!(within["goals"][0]["origin_at"], rows[59]["created_at"]);
    assert_ne!(
        within["goals"][0]["origin_at"],
        within["goals"][0]["created_at"]
    );
    assert_eq!(within["goals"][0]["member_count"], 7);
    assert_eq!(within["goals"][0]["group_count"], 0);
    assert_eq!(
        within["goals"][0]["grant"]["roots"],
        within["default_grant"]["roots"]
    );
    assert_eq!(
        within["goals"][0]["grant"]["runtimes"],
        json!({"ios_simulator":false,"docker":false})
    );
    assert_eq!(within["goals"][0]["intent"], "work");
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
        db.execute("INSERT INTO artifacts(id,goal_id,task_id,member_id,name,path,hash,created_at,status,message_id)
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
fn snapshot_filters_cards_notices_and_revoked_followups() -> Result<()> {
    let (_tmp, s) = setup()?;
    let (goal,decision,follow_id)=s.write(|db|{
        let accepted=ingress::send(db,&json!({"text":"建立工作","request_id":"records"}))?;
        let task=field(&accepted,"task_id");
        let goal=control::create_goal(db,task,"co-1","工作","读取原文")?;
        control::understand(db,task,"co-1","对照人类原话")?;
        let decision=control::propose(db,task,"co-1",json!({"kind":"question","title":"检查哪一项？","text":"选择材料",
            "id":"伪造编号","status":"伪造状态","options":["第一项","第二项"],"extra":"不可见字段"}))?;
        control::propose(db,task,"co-1",json!({"kind":"idea","title":"试验","text":"新想法"}))?;
        message(db,task,"","reminder","已到期",json!({}))?;
        message(db,task,"","failure","需要核对",json!({}))?;
        let f=follow::create(db,task,"co-1",&json!({"kind":"reminder","due_at":now()+600_000,"repeat":120_000,"text":"复查"}))?;
        db.execute("UPDATE follows SET baseline='隐藏基线',observed='私有材料' WHERE id=?",[&f])?;
        Ok((goal,decision,f))
    })?;
    let first = inspect(&s, json!({"goal_id":goal}))?;
    assert_eq!(first["follows"][0]["repeat"], "每 2 分钟");
    assert_eq!(first["notices"].as_array().unwrap().len(), 3);
    let d = first["decisions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["id"] == decision)
        .unwrap();
    assert_eq!(d["conversation_id"], "");
    assert_eq!(d["goal_id"], goal);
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
        control::apply(db, &s.root, &json!({"action":"pause","id":goal,"rev":1}))?;
        Ok(())
    })?;
    let second = inspect(&s, json!({"goal_id":goal}))?;
    assert_eq!(second["notices"].as_array().unwrap().len(), 2);
    assert_eq!(second["follows"], json!([]));
    assert_eq!(second["goals"][0]["status"], "人工暂停");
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
    let shared = tempfile::tempdir()?;
    let dir = shared.path().canonicalize()?;
    let (goal, key) = s.write(|db| {
        let file = ingress::stage(
            db,
            &json!({"type":"audio/mp3","name":"原始音频.mp3","data":"SUQzAA=="}),
        )?;
        let accepted = ingress::send(
            db,
            &json!({"media":[file["id"]],"request_id":"clip","text":""}),
        )?;
        let task = field(&accepted, "task_id");
        let goal = control::create_goal(db, task, "co-1", "目标", "处理音频")?;
        let proposal = control::propose(
            db,
            task,
            "co-1",
            json!({
                "kind":"proposal","title":"调整目标与授权","text":"写入共享目录",
                "goal":"发送并转写","grant":{"roots":[dir]}
            }),
        )?;
        control::apply(
            db,
            &s.root,
            &json!({
                "action":"approve","id":proposal,"rev":1,"goal":"离线转写",
                "grant":{"roots":[]}
            }),
        )?;
        Ok((goal, proposal))
    })?;
    let v = inspect(&s, json!({"goal_id":goal}))?;
    assert_eq!(v["goals"][0]["origin_media"], "原始音频.mp3");
    assert_eq!(v["goals"][0]["goal"], "离线转写");
    assert_eq!(v["decisions"].as_array().unwrap().len(), 1);
    let d = &v["decisions"][0];
    assert_eq!(d["id"], key);
    assert_eq!(d["status"], "已批准");
    assert_eq!(d["conversation_id"], "");
    assert_eq!(d["goal"], "发送并转写");
    assert_eq!(d["approved_goal"], "离线转写");
    assert_eq!(d["grant"]["roots"], json!([dir]));
    assert_eq!(d["approved_grant"]["roots"], json!([]));
    let source = &v["revisions"][0];
    assert_eq!(source["kind"], "grant");
    assert_eq!(source["message_id"], d["message_id"]);
    assert_eq!(source["conversation_id"], "");
    assert_eq!(source["grant"], d["approved_grant"]);
    assert_eq!(v["notices"], json!([]));
    Ok(())
}

#[test]
fn artifact_history_is_scoped_and_only_requested_native_evidence_is_shown() -> Result<()> {
    let (_tmp, store) = setup()?;
    let (message, correction, result, output_hash) = store.write(|db| {
        let sent = ingress::send(db, &json!({"text":"按原条件验收","request_id":"origin"}))?;
        let task = field(&sent,"task_id");
        for (id, prior, at, status) in [("old","",1,"需要修正"), ("new","old",2,"已验证")] {
            db.execute("INSERT INTO artifacts(id,goal_id,task_id,member_id,name,path,hash,created_at,status,supersedes)
                VALUES(?,'',?,'en-1','验收记录','不应发送的绝对路径',?,?,?,?)",params![id,task,sha(id),at,status,prior])?;
        }
        event(db,"receipt",task,"en-1",json!({"stage":"completed","attempt_id":"producer",
            "item":{"type":"commandExecution","command":"不应发送的另一份成果命令"}}))?;
        event(db,"result.submitted",task,"en-1",json!({"text":"另一份声明","attempt_id":"producer"}))?;
        event(db,"receipt",task,"en-1",json!({"stage":"completed","attempt_id":"producer",
            "item":{"type":"mcpToolCall","server":"materials","tool":"filter",
            "arguments":{"apiKey":"不应发送的密钥","filter":"筛选材料"},"result":{"answer":"找到反例"}}}))?;
        let issue = event(db,"result.submitted",task,"en-1",json!({"text":"原声明","artifact":"old","attempt_id":"producer"}))?;
        let rejected=event(db,"receipt",task,"ve-1",json!({"attempt_id":"first","stage":"completed",
            "item":{"type":"commandExecution","command":"run-tests","exitCode":1,"aggregatedOutput":"缺少条件"}}))?;
        event(db,"verification.submitted",task,"ve-1",json!({
            "candidate":{"id":"old"},"stale":true,"method":"过时的方法","verdict":"unknown",
            "attempt_id":"first","rejected_receipts":[{"id":rejected}]
        }))?;
        let correction = event(db,"result.correction",task,"ch-3",json!({
            "text":"原条件缺失","artifact":"old","corrects":issue,"trigger":sent["message_id"],
            "category":"team_error","evidence":"反例仍失败","private":"不应发送的私有上下文"
        }))?;
        let result = event(db,"result.submitted",task,"en-1",json!({"artifact":"new","repair":{"correction":correction}}))?;
        event(db,"repair.submitted",task,"en-1",json!({
            "text":"修复声明","artifact":"new","result":result,"previous_artifact":"old",
            "correction":correction,"cause_type":"implementation","failure_case":"空值","regression_case":"非空值",
            "diagnosis":"处理空值时提前退出","rev":3,"goal_rev":2
        }))?;
        let mut refs=Vec::new();
        for (attempt,member,kind,late,stage) in [
            ("other","ve-1","commandExecution",false,"completed"),
            ("verify","co-1","commandExecution",false,"completed"),
            ("verify","ve-1","reasoning",false,"completed"),
            ("verify","ve-1","commandExecution",true,"completed"),
            ("verify","ve-1","commandExecution",false,"started"),
            ("verify","ve-1","mcpToolCall",false,"completed"),
        ] {
            let id=event(db,"receipt",task,member,json!({"stage":stage,"attempt_id":attempt,
                "late":late,"item":{"type":kind,"tool":"mcp__e0_record_read","result":"不应发送的调用",
                "command":"不应发送的命令"}}))?;
            refs.push(json!({"id":id}));
        }
        let output = format!("原例通过\n{}\n回归通过","测试样本".repeat(7000));
        let id=event(db,"receipt",task,"ve-1",json!({
            "attempt_id":"verify","action":"run","stage":"completed","session":"不应发送的会话",
            "item":{"type":"commandExecution","command":"run-tests","exitCode":0,
                "cwd":"本次复测","aggregatedOutput":output}
        }))?;
        refs.push(json!({"id":id}));
        event(db,"receipt",task,"ve-1",json!({
            "attempt_id":"verify","stage":"completed","item":{"type":"commandExecution","command":"不应发送的未关联命令"}
        }))?;
        event(db,"verification.submitted",task,"ve-1",json!({
            "attempt_id":"verify","artifact":"new","correction":correction,"failure_observed":"原例通过",
            "regression_observed":"回归通过","method":"重跑","expected":"成功","observed":"成功",
            "scope":"本机","gaps":"尚无其他平台","verdict":"supported","stale":false,"receipts":refs,
            "failure_receipts":[id],"regression_receipts":[id]
        }))?;
        Ok((sent["message_id"].clone(),correction,result,sha(&output)))
    })?;
    let summary = inspect(&store, json!({}))?;
    assert!(summary["artifacts"][0]["trace"].is_null());
    assert_eq!(summary["artifacts"][0]["supersedes"], "old");
    assert!(
        summary["collaboration"]["feed"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["command"] == "run-tests")
    );
    let detail = inspect(&store, json!({"artifact_id":"new"}))?;
    assert!(detail["collaboration"].is_null());
    assert!(detail["artifacts"][1]["trace"].is_null());
    assert!(!detail.to_string().contains("不应发送"));
    let trace = &detail["artifacts"][0]["trace"];
    assert_eq!(trace.as_array().unwrap().len(), 3);
    assert_eq!(trace[0]["id"], correction);
    assert_eq!(trace[0]["trigger"], message);
    assert_eq!(trace[0]["trigger_goal_id"], "");
    assert_eq!(trace[1]["result"], result);
    assert_eq!(trace[1]["goal_rev"], 2);
    assert_eq!(trace[2]["verdict"], "supported");
    assert_eq!(trace[2]["regression_observed"], "回归通过");
    assert_eq!(trace[2]["receipts"].as_array().unwrap().len(), 1);
    let receipt = &trace[2]["receipts"][0];
    assert_eq!(receipt["exit_code"], 0);
    assert_eq!(receipt["input"], "run-tests");
    assert_eq!(receipt["failure_case"], true);
    assert_eq!(receipt["regression_case"], true);
    assert!(field(receipt, "output").contains(&output_hash));
    assert!(field(receipt, "output").starts_with("原例通过"));
    assert!(field(receipt, "output").ends_with("回归通过"));
    let old = inspect(&store, json!({"artifact_id":"old"}))?;
    let source = &old["artifacts"][1]["trace"][0]["receipts"];
    assert_eq!(source.as_array().unwrap().len(), 1);
    assert!(field(&source[0], "input").contains("筛选材料"));
    assert!(field(&source[0], "output").contains("找到反例"));
    assert!(!old.to_string().contains("不应发送"));
    assert_eq!(old["artifacts"][1]["trace"][1]["stale"], true);
    assert_eq!(
        old["artifacts"][1]["trace"][1]["receipts"][0]["rejected"],
        true
    );
    assert_eq!(
        old["artifacts"][1]["trace"][1]["receipts"][0]["exit_code"],
        1
    );
    assert!(!old.to_string().contains("修复声明"));
    assert!(inspect(&store, json!({"artifact_id":"missing"})).is_err());
    Ok(())
}

#[test]
fn only_targeted_corrections_mark_a_reply_and_keep_the_original() -> Result<()> {
    let (_tmp, s) = setup()?;
    let (task,first,other)=s.write(|db| {
        let accepted=ingress::send(db,&json!({"text":"对账","request_id":"check"}))?;
        let task=field(&accepted,"task_id");
        let first=message(db,task,"co-1","answer","两份材料一致",json!({}))?;
        let other=message(db,task,"co-1","answer","序号已经核对",json!({}))?;
        db.execute("UPDATE tasks SET state='done' WHERE id=?",[task])?;
        ingress::send(db,&json!({"text":"纠正：另一个问题","request_id":"ordinary","reply_to":other,"task_id":task}))?;
        Ok((task.to_owned(),first,other))
    })?;
    let id=s.write(|db|{
        let reply=ingress::send(db,&json!({"text":"第二页日期不一致","intent":"team_error","reply_to":first,"task_id":task,"request_id":"correction"}))?;
        Ok(reply["message_id"].clone())
    })?;
    let after = inspect(&s, json!({}))?;
    let find = |key: &Value| {
        after["messages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["id"] == *key)
            .unwrap()
    };
    let old = find(&json!(first));
    assert_eq!(old["text"], "两份材料一致");
    assert_eq!(old["overturned_by"], id);
    assert_eq!(find(&id)["intent"], "team_error");
    assert_eq!(find(&json!(other))["overturned_by"], Value::Null);
    let promote = |id: &str| {
        s.write(|db| control::apply(db, &s.root, &json!({"action":"require_work","id":id})))
    };
    assert!(promote(&first).is_err());
    let correction = s.write(|db| {
        let delivered: String = db.query_row(
            "SELECT id FROM events WHERE kind='message.delivered'
            AND json_extract(data,'$.message_id')=?",
            [&other],
            |r| r.get(0),
        )?;
        event(
            db,
            "result.correction",
            &task,
            "co-1",
            json!({"corrects":delivered,"category":"team_error"}),
        )
    })?;
    let updated = inspect(&s, json!({}))?;
    let corrected = updated["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == other)
        .unwrap();
    assert_eq!(corrected["correction_event"], correction);
    assert!(promote(&other).is_err());
    s.read(|db| {
        assert_eq!(
            db.query_row(
                "SELECT count(*) FROM problem_signals WHERE code='human_correction'",
                [],
                |r| r.get::<_, i64>(0)
            )?,
            1
        );
        Ok(())
    })?;
    Ok(())
}

#[test]
fn direct_goal_is_a_single_human_decision_with_origin_and_attachments() -> Result<()> {
    let (_tmp, s) = setup()?;
    let media = s.write(|db| {
        ingress::stage(
            db,
            &json!({"name":"原始清单.json","type":"application/json","data":"e30="}),
        )
    })?;
    let p = json!({"request_id":"direct","text":"逐份核对清单","goal_id":"","intent":"work","new_goal":{"name":"核对材料"},"media":[media["id"]]});
    let send = || s.write(|db| once(db, "message.send", &p, || ingress::send(db, &p)));
    let response = send()?;
    assert_eq!(send()?, response);
    let goal = field(&response, "goal_id");
    assert!(!goal.is_empty(), "建立目标不能仅在总对话中收件");
    let v = inspect(&s, json!({"goal_id":goal}))?;
    assert_eq!(v["goals"].as_array().unwrap().len(), 1);
    let g = &v["goals"][0];
    assert_eq!(g["name"], "核对材料");
    assert_eq!(g["goal_rev"], 1);
    assert_eq!(g["origin_id"], response["message_id"]);
    assert_eq!(g["origin"], p["text"]);
    assert_eq!(g["origin_conversation_id"], goal);
    assert_eq!(
        g["grant"],
        json!({"roots":[],"runtimes":{"ios_simulator":false,"docker":false}})
    );
    assert_eq!(v["messages"][0]["author"], "human");
    assert_eq!(v["messages"][0]["media"][0]["id"], media["id"]);
    assert_eq!(inspect(&s, json!({"goal_id":""}))?["messages"], json!([]));
    s.read(|db| {
        assert_eq!(
            one(
                db,
                "SELECT member_id FROM events WHERE kind='goal.created' AND goal_id=?",
                [goal]
            )?["member_id"],
            "human"
        );
        assert_eq!(
            one(
                db,
                "SELECT member_id FROM revisions WHERE kind='goal' AND goal_id=?",
                [goal]
            )?["member_id"],
            "human"
        );
        assert_eq!(
            one(
                db,
                "SELECT member_id FROM jobs WHERE task_id=?",
                [field(&response, "task_id")]
            )?["member_id"],
            g["coordinator"]
        );
        Ok(())
    })?;
    s.write(|db| {
        for rev in [0, 1] {
            db.execute(
                "INSERT INTO decisions(id,goal_id,task_id,message_id,kind,card,created_at,goal_rev)
                VALUES(?,?,'','','grant','{}',1,?)",
                params![format!("grant-{rev}"), goal, rev],
            )?;
        }
        control::apply(
            db,
            &s.root,
            &json!({"id":goal,"action":"rename","text":"清单核对","rev":1}),
        )
    })?;
    let renamed = inspect(&s, json!({"goal_id":goal}))?;
    assert_eq!(renamed["goals"][0]["name"], "清单核对");
    assert_eq!(renamed["goals"][0]["goal_rev"], 1);
    s.read(|db| {
        let proposals = query(
            db,
            "SELECT goal_rev FROM decisions WHERE goal_id=? ORDER BY id",
            [goal],
        )?;
        assert_eq!(
            proposals,
            vec![json!({"goal_rev":0}), json!({"goal_rev":2})]
        );
        Ok(())
    })?;
    Ok(())
}

#[test]
fn direct_goal_rejects_other_context_and_rolls_back_invalid_files() -> Result<()> {
    let (_tmp, s) = setup()?;
    for p in [
        json!({"text":" ","new_goal":{"name":"无效"}}),
        json!({"text":"说明","new_goal":{"name":"越权","grant":{"roots":["/"]}}}),
        json!({"text":"说明","new_goal":{"name":""},"media":["不存在"]}),
        json!({"text":"说明","goal_id":"plan","new_goal":{"name":""}}),
    ] {
        assert!(s.write(|db| ingress::send(db, &p)).is_err());
    }
    assert_eq!(inspect(&s, json!({}))?["goals"], json!([]));
    let unnamed = s.write(|db| {
        ingress::send(
            db,
            &json!({"text":"核对旅途上的每张相片","new_goal":{"name":""}}),
        )
    })?;
    assert!(!field(&unnamed, "goal_id").is_empty());
    assert_eq!(
        inspect(&s, json!({}))?["goals"][0]["goal"],
        "核对旅途上的每张相片"
    );
    Ok(())
}

#[test]
fn live_group_activity_is_projected_from_current_receipts_only() -> Result<()> {
    let (_tmp, s) = setup()?;
    s.write(|db| {
        db.execute("INSERT INTO goals(id,name,goal,grant_json,origin_id,created_at,updated_at) VALUES('plan','复核','复核',(SELECT default_grant FROM settings),'',1,1)",[])?;
        for team in ["left","right"] {
            db.execute("INSERT INTO groups(id,name,goal_id,creator,status,mission,workspace,created_at) VALUES(?1,?1,'plan','core','active','核对','',1)",[team])?;
            db.execute("INSERT INTO members(id,group_id,role,name,status,created_at) VALUES(?1||'-en-1',?1,'en','工程师','active',1)",[team])?;
        }
        db.execute("INSERT INTO tasks(id,flow_id,goal_id,group_id,member_id,source,title,state,created_at,updated_at,origin,snapshot)
            VALUES('test','f','plan','left','left-en-1','','运行验收','running',1,2,'group','{}')",[])?;
        db.execute("INSERT INTO handoffs(id,task_id,goal_id,sender,recipient,text,created_at,kind,source_job)
            VALUES('handoff','test','plan','left-en-1','left-co-1','已完成标题核对',2,'result','test-job')",[])?;
        event(db,"receipt","test","left-en-1",json!({"stage":"completed","item":{"type":"reasoning","summary":["对比两份结果"],"content":"内部字段不应展示"}}))?;
        event(db,"receipt","test","left-en-1",json!({"stage":"started","item":{"type":"commandExecution","command":"cargo test","aggregatedOutput":"不要展示输出"}}))?;
        event(db,"receipt","test","left-en-1",json!({"stage":"started","late":true,"item":{"type":"commandExecution","command":"迟到的动作"}}))?;
        for i in 0..3 {
            let key = format!("m-{i}");
            db.execute("INSERT INTO group_messages(id,goal_id,task_id,from_group,to_group,member_id,kind,text,created_at) VALUES(?,'plan','test','left','right','left-en-1','direct',?,?)",params![key,format!("材料第{i}份"),i])?;
            event(db,"group.message","test","left-en-1",json!({"message_id":key,"from_group":"left","to_group":"right","kind":"direct"}))?;
        }
        Ok(())
    })?;
    let v = inspect(&s, json!({}))?;
    let state = &v["collaboration"];
    assert_eq!(state["now"][0]["action"], "正在运行 cargo test");
    assert_eq!(state["now"][0]["state"], "working");
    assert_eq!(state["links"][0]["count"], 3);
    assert_eq!(state["links"][0]["latest"], "材料第2份");
    assert!(!state.to_string().contains("对比两份结果"));
    let group = inspect(
        &s,
        json!({"kind":"activity","group_id":"left","goal_id":"plan"}),
    )?;
    assert!(!group.to_string().contains("对比两份结果"));
    let steps = inspect(
        &s,
        json!({"kind":"activity","group_id":"left","goal_id":"plan","task_id":"test"}),
    )?;
    assert!(steps.to_string().contains("运行命令"));
    for forbidden in ["对比两份结果", "reasoning", "cargo test", "已完成标题核对"] {
        assert!(!steps.to_string().contains(forbidden));
    }
    assert!(group.to_string().contains("已完成标题核对"));
    for forbidden in ["内部字段不应展示", "不要展示输出", "迟到的动作"] {
        assert!(!group.to_string().contains(forbidden));
    }
    let lines = inspect(
        &s,
        json!({"kind":"activity","goal_id":"plan","pair":["right","left"]}),
    )?;
    assert_eq!(lines["entries"].as_array().unwrap().len(), 3);
    assert_eq!(lines["entries"][0]["text"], "材料第0份");
    // 同毫秒内的交接按落库顺序排列，故意反向编号，并让分页切在这一批中间。
    s.write(|db| {
        for n in 0..65 {
            db.execute("INSERT INTO handoffs(id,task_id,goal_id,sender,recipient,text,created_at,kind,source_job)
                VALUES(?1,'test','plan','left-en-1','left-co-1',?2,3,'result',?1)",
                params![format!("item-{:02}",64-n), format!("复核第{n}份")])?;
        }
        Ok(())
    })?;
    let mut q = json!({"kind":"activity","group_id":"left","goal_id":"plan"});
    // 对话轮次的初始上界不能把续接毫秒里的交接也取进来。
    for cut in [
        json!({"at":3,"id":""}),
        json!({"at":3,"id":"","position":0}),
    ] {
        let mut prior = q.clone();
        prior["task_id"] = json!("test");
        prior["before"] = cut;
        let first = inspect(&s, prior)?;
        let rows = first["entries"].as_array().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["id"], "handoff");
        assert_eq!(rows[0]["text"], "交回结果");
    }
    let newest = inspect(&s, q.clone())?;
    q["before"] = newest["before"].clone();
    let earlier = inspect(&s, q)?;
    let items: Vec<_> = [&earlier, &newest]
        .into_iter()
        .flat_map(|p| p["entries"].as_array().unwrap())
        .filter(|entry| entry["at"] == 3)
        .map(|entry| field(entry, "text"))
        .collect();
    assert_eq!(
        items,
        (0..65).map(|n| format!("复核第{n}份")).collect::<Vec<_>>()
    );
    assert!(
        inspect(
            &s,
            json!({"kind":"activity","group_id":"left","goal_id":""})
        )
        .is_err()
    );
    s.write(|db| {
        db.execute("UPDATE tasks SET state='done' WHERE id='test'", [])?;
        Ok(())
    })?;
    assert_eq!(inspect(&s, json!({}))?["collaboration"]["now"], json!([]));
    Ok(())
}

#[test]
fn core_handoffs_keep_full_text_filter_and_page() -> Result<()> {
    let (_temp, s) = setup()?;
    let text = "核对".repeat(220);
    s.write(|db|{
        let msg=ingress::send(db,&json!({"request_id":"core-only","text":"核对"}))?;
        let task=field(&msg,"task_id");
        for i in 0..65 {
            db.execute("INSERT INTO handoffs(id,task_id,goal_id,sender,recipient,text,created_at,kind,source_job)
                VALUES(?1,?2,'','co-1','en-1',?3,?4,'result','job')",params![format!("交接{i}"),task,text,i])?;
        }
        Ok(())
    })?;
    let v = inspect(&s, json!({}))?;
    assert_eq!(v["handoff_count"], 65);
    assert_eq!(v["handoffs"][0]["text"], text);
    let first = inspect(
        &s,
        json!({"kind":"handoffs","query":"核对","member_id":"en-1"}),
    )?;
    assert_eq!(first["total"], 65);
    let next = inspect(&s, json!({"kind":"handoffs","before":first["before"]}))?;
    assert_eq!(next["rows"].as_array().unwrap().len(), 5);
    assert_eq!(next["rows"][4]["id"], "交接0");
    assert_eq!(
        inspect(&s, json!({"kind":"handoffs","member_id":"ch-1"}))?["total"],
        0
    );
    Ok(())
}

#[test]
fn human_changes_show_and_search_the_proposal_without_its_private_fields() -> Result<()> {
    let (_tmp, s) = setup()?;
    s.write(|db| {
        db.execute(
            "INSERT INTO proposals(id,kind,author,reason,change,digest,nonce,generation,created_at)
             VALUES('pr1','grant','human','开启运行环境：模拟器','{}','不展示摘要','不展示随机值',1,1)",
            [],
        )?;
        for kind in ["approval.proposed", "approval.applied"] {
            event(db, kind, "", "human", json!({"proposal_id":"pr1","payload":"不展示原文"}))?;
        }
        Ok(())
    })?;
    let recent = inspect(&s, json!({}))?;
    let head = &recent["collaboration"]["changes"][0];
    assert_eq!(head["reason"], "开启运行环境：模拟器");
    let page = inspect(&s, json!({"kind":"changes","human":true,"query":"模拟器"}))?;
    assert_eq!(page["total"], 2);
    assert_eq!(&page["rows"][0], head);
    assert_eq!(page["rows"][1]["proposal_kind"], "grant");
    assert!(!page.to_string().contains("不展示"));
    Ok(())
}

#[test]
fn changes_page_counts_and_filters_before_the_global_preview_limit() -> Result<()> {
    let (_tmp, s) = setup()?;
    let initial = inspect(&s, json!({}))?["collaboration"]["changes"]
        .as_array()
        .unwrap()
        .len();
    let oldest = s.write(|db| {
        db.execute(
            "INSERT INTO goals(id,name,goal,grant_json,origin_id,created_at,updated_at)
            VALUES('early','排期_%','旧目标',(SELECT default_grant FROM settings),'',1,1)",
            [],
        )?;
        db.execute(
            "INSERT INTO groups(id,name,goal_id,creator,status,mission,workspace,created_at)
            VALUES('first','核对组','early','core','active','核对','',1)",
            [],
        )?;
        let mut oldest = String::new();
        for i in 0..65 {
            let key = event(
                db,
                if i == 0 {
                    "group.delivered"
                } else {
                    "member.handoff"
                },
                "job-old",
                "first-en-1",
                json!({"group_id":"first","goal_id":"early","text":"不公开事件正文"}),
            )?;
            if i == 0 {
                oldest = key;
            }
        }
        event(
            db,
            "receipt",
            "job-old",
            "first-en-1",
            json!({"group_id":"first","goal_id":"early"}),
        )?;
        event(db, "goal.rename", "", "human", json!({"goal_id":"early"}))?;
        for _ in 0..115 {
            event(
                db,
                "group.created",
                "",
                "host",
                json!({"group_id":"other","goal_id":"later"}),
            )?;
        }
        Ok(oldest)
    })?;
    let preview = inspect(&s, json!({"goal_id":"early"}))?;
    let head = preview["collaboration"]["changes"].as_array().unwrap();
    assert_eq!(head.len(), 100);
    assert!(head.iter().all(|r| r["goal_id"] == "later"));
    let changes = |mut q: Value| {
        q["kind"] = json!("changes");
        inspect(&s, q)
    };
    let count = changes(json!({"goal_id":"early","count_only":true}))?;
    assert_eq!(count["total"], 66);
    assert_eq!(count["rows"], json!([]));
    assert_eq!(changes(json!({}))?["total"], initial + 181);
    let first = changes(json!({"group_id":"first"}))?;
    assert_eq!(first["total"], 65);
    assert_eq!(first["rows"].as_array().unwrap().len(), 60);
    assert!(first["before"].is_number());
    assert!(!first.to_string().contains("不公开事件正文"));
    let tail = changes(json!({"group_id":"first","before":first["before"]}))?;
    assert_eq!(tail["total"], 65);
    assert_eq!(tail["rows"].as_array().unwrap().len(), 5);
    assert_eq!(tail["rows"][4]["id"], oldest);
    assert!(tail.get("before").is_none());
    assert_eq!(
        changes(json!({"member_id":"first-en-1","query":"排期_%"}))?["total"],
        65
    );
    assert_eq!(
        changes(json!({"task_id":"job-old","query":"核对组","category":"member"}))?["total"],
        64
    );
    assert_eq!(
        changes(json!({"goal_id":"early","query":"交付","matching_kinds":["group.delivered"]}))?["rows"]
            [0]["id"],
        oldest
    );
    assert_eq!(
        changes(json!({"group_id":"first","query":"EN-1","category":"group"}))?["total"],
        1
    );
    assert_eq!(
        changes(json!({"goal_id":"early","human":true}))?["total"],
        1
    );
    assert_eq!(
        changes(json!({"goal_id":"later","group_id":"first"}))?["total"],
        0
    );
    Ok(())
}

#[test]
fn page_keeps_the_right_originals_and_searches_only_host_steps() -> Result<()> {
    let (_tmp, s) = setup()?;
    let (a, b, c) = s.write(|db| {
        let a = ingress::send(db, &json!({"text":"甲的原话"}))?;
        let b = ingress::send(db, &json!({"text":"乙的原话"}))?;
        let c = ingress::send(
            db,
            &json!({"text":"甲的新条件","task_id":a["task_id"],"reply_to":a["message_id"]}),
        )?;
        assert_eq!(c["task_id"], a["task_id"]);
        for i in 0..61 {
            message(db, "", "", "reminder", &format!("旧通知{i}"), json!({}))?;
        }
        for (n, source, kind) in [
            (1, &b, "answer"),
            (2, &a, "answer"),
            (3, &c, "answer"),
            (4, &a, "reasoning"),
            (5, &a, "thinking"),
            (6, &b, "update"),
        ] {
            let text = if kind == "answer" {
                format!("答复{n}")
            } else {
                format!("private summary {n}")
            };
            let reply = if n == 3 {
                ""
            } else {
                field(source, "message_id")
            };
            db.execute(
                "INSERT INTO messages(id,at,role,task_id,kind,text,reply_to,member_id)
                VALUES(?,?,'core',?,?,?,?,'co-1')",
                params![id("M"), now(), field(source, "task_id"), kind, text, reply],
            )?;
        }
        db.execute(
            "INSERT INTO groups(id,name,goal_id,creator,status,mission,workspace,created_at,kind)
            VALUES('repair','修复群','','core','active','改进布局','',1,'service')",
            [],
        )?;
        event(
            db,
            "task.delegated",
            field(&a, "task_id"),
            "co-1",
            json!({"to_group":"repair","text":"private summary"}),
        )?;
        Ok((a, b, c))
    })?;
    let v = inspect(&s, json!({}))?;
    let rows = v["messages"].as_array().unwrap();
    assert_eq!(rows.len(), 60);
    assert_eq!(v["has_more"], true);
    for (i, source) in [&b, &a, &c].into_iter().enumerate() {
        let answer = &rows[56 + i];
        assert_eq!(answer["text"], format!("答复{}", i + 1));
        assert_eq!(
            answer["question"]["id"],
            source["message_id"],
            "第 {} 条答复 {answer}",
            i + 1
        );
    }
    assert_eq!(rows[59]["text"], "更新进展");
    assert!(!v["messages"].to_string().contains("private summary"));
    let hidden = inspect(&s, json!({"kind":"messages","query":"private summary"}))?;
    assert_eq!(hidden["messages"], json!([]));
    let activity = inspect(
        &s,
        json!({"kind":"activity","goal_id":"","group_id":"core","task_id":a["task_id"]}),
    )?;
    assert!(activity.to_string().contains("委派给修复群"));
    assert!(!activity.to_string().contains("private summary"));
    Ok(())
}
