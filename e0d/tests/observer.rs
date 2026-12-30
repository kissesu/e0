//! 真实 WAL 只读观测。测试目录独立，不进入正式数据或模型路径。
use anyhow::Result;
use e0d::{
    db::{self, Store, event, field, now, one},
    ensemble, ingress, observer,
};
use rusqlite::params;
use serde_json::{Value, json};
use std::fs;
use tempfile::TempDir;
struct Lab {
    _dir: TempDir,
    store: Store,
}
impl Lab {
    fn new() -> Result<Self> {
        let dir = tempfile::tempdir()?;
        let store = Store::create(&dir.path().join("隔离 % ? #"))?;
        store.write(|db| ensemble::init(db, &store.root))?;
        Ok(Self { _dir: dir, store })
    }
    fn query(&self, args: Value) -> Result<Value> {
        observer::query(&self.store, &args)
    }
    fn input(&self, text: &str) -> Result<Value> {
        self.store
            .write(|db| ingress::send(db, &json!({"text":text})))
    }
    fn counts(&self) -> Result<Value> {
        self.store.read(|db|one(db,"SELECT (SELECT count(*) FROM events) events,
       (SELECT count(*) FROM tasks) tasks,(SELECT count(*) FROM jobs) jobs,(SELECT count(*) FROM messages) messages,
       (SELECT count(*) FROM requests) requests,(SELECT count(*) FROM outbox) outbox",[]))
    }
}
#[test]
fn team_goal_labels_follow_the_workspace_without_exposing_the_source_directory() -> Result<()> {
    let lab = Lab::new()?;
    lab.store.write(|db| {
        db.execute("INSERT INTO goals(id,name,goal,grant_json,origin_id,created_at,updated_at)
            VALUES('e0-self','改进 e0','测试','{}','',?1,?1)", [now()])?;
        Ok(())
    })?;
    let current = || lab.query(json!({"kind":"network","goal_id":"e0-self"}));
    let preset = &current()?["goals"][0];
    assert_eq!(preset["status"], "未指定目录");
    assert_eq!(preset["group_count"], 0);
    lab.store.write(|db| {
        db.execute(
            "UPDATE approval_policy SET body=? WHERE kind='source'",
            [json!({"directory":"/示例目录"}).to_string()],
        )?;
        Ok(())
    })?;
    let ready = current()?;
    assert_eq!(ready["goals"][0]["status"], "推进中");
    assert!(!ready.to_string().contains("示例目录"));
    let past = lab.query(json!({"kind":"network","to":now()}))?;
    assert_eq!(past["goals"][0]["status"], "未知");
    Ok(())
}

#[test]
fn only_real_messages_create_edges_and_core_is_unique() -> Result<()> {
    let lab = Lab::new()?;
    let empty = lab.query(json!({"kind":"network"}))?;
    assert_eq!(empty["groups"].as_array().unwrap().len(), 2);
    assert_eq!(empty["groups"][0]["member_count"], 7);
    assert_eq!(empty["edges"], json!([]));
    let first = lab.input("核心群请接手")?;
    let task = field(&first, "task_id");
    lab.store.write(|db|{
       let at=now();
       db.execute("INSERT INTO goals(id,name,goal,grant_json,origin_id,created_at,updated_at)
            VALUES('goal','真实目标','保留原话','{}',?1,?2,?2)",params![field(&first,"message_id"),at])?;
       db.execute("UPDATE tasks SET goal_id='goal',goal_rev=1,state='running' WHERE id=?",[task])?;
       db.execute("INSERT INTO groups(id,name,goal_id,creator,status,mission,workspace,created_at) VALUES('child','调查组','goal','core','active','调查','',?)",[at])?;
       db.execute("INSERT INTO members(id,group_id,role,name,status,created_at) VALUES('child-co','child','co','协调者','active',?)",[at])?;
       event(db,"group.created",task,"co-1",json!({"group_id":"child","creator":"core"}))?;
       Ok(())
    })?;
    let before = lab.query(json!({"kind":"network"}))?;
    let first_line = lab.query(json!({"kind":"network","boards":true}))?;
    assert_eq!(first_line["edges"][0]["last_target"], "core");
    assert_eq!(before["goals"][0]["group_count"], 1);
    assert_eq!(before["goals"][0]["member_count"], 1);
    assert_eq!(before["groups"][0]["goal_ids"], json!(["goal"]));
    assert_eq!(
        before["edges"],
        json!([{"source":"human","target":"core","count":1}])
    );
    lab.store.write(|db| {
        for (i, from, to) in [(1, "core", "child"), (2, "child", "core")] {
            event(
                db,
                "group.message",
                task,
                "co-1",
                json!({"from_group":from,"to_group":to,"message_id":format!("消息{i}")}),
            )?;
        }
        Ok(())
    })?;
    let counts = lab.counts()?;
    let summary = lab.query(json!({"kind":"network","visible_goals":[]}))?;
    assert_eq!(summary["groups"].as_array().unwrap().len(), 1);
    assert_eq!(summary["edges"].as_array().unwrap().len(), 1);
    let detail =
        lab.query(json!({"kind":"network","visible_goals":["goal"],"after":before["cursor"]}))?;
    assert!(
        detail["edges"]
            .as_array()
            .unwrap()
            .contains(&json!({"source":"child","target":"core","count":2}))
    );
    assert_eq!(detail["task_count"], 1);
    assert_eq!(counts, lab.counts()?);

    // 范围结束后才加入的成员和释放的群不能被倒推到范围内。
    let end = now();
    lab.store.write(|db| {
        db.execute("INSERT INTO members(id,group_id,role,name,status,created_at) VALUES('later','child','ve','后来加入','active',?)", [end+1])?;
        db.execute("UPDATE groups SET status='released' WHERE id='child'", [])?;
        db.execute("INSERT INTO group_lifecycle(group_id,stage,task_id,author_id,reason,work_scope,steward,updated_at)
            VALUES('child','released',?,'co-1','测试','','core',?)", params![task,end+2])?;
        db.execute("UPDATE tasks SET state='done',updated_at=? WHERE id=?",params![end+2,task])?;
        Ok(())
    })?;
    let past = lab.query(json!({"kind":"network","to":end,"roster":true,"group_id":"child"}))?;
    assert_eq!(past["groups"][0]["done"], Value::Null);
    let group = &past["groups"][1];
    assert_eq!(group["status"], "未知");
    assert_eq!(group["members"].as_array().unwrap().len(), 1);
    assert_eq!(group["members"][0]["status"], "未知");
    let after = lab.query(json!({"kind":"network","to":end+3,"group_id":"child"}))?;
    assert_eq!(after["groups"][1]["status"], "已解散");
    assert_eq!(after["groups"][0]["done"], 1);
    Ok(())
}

#[test]
fn evidence_by_object_is_bound_to_the_attempt_and_contains_no_private_session_data() -> Result<()> {
    let lab = Lab::new()?;
    let receipt = lab.input("将定时唤醒和自主决定分别核对")?;
    let task = field(&receipt, "task_id");
    let msg = field(&receipt, "message_id");
    let (other,secret,notice)=lab.store.write(|db|{
        let at=now();
        for (attempt,member,code) in [("first","co-1",0),("other","ve-1",2)]{
            db.execute("INSERT INTO attempts(id,job_id,task_id,member_id,rev,created_at,state,provider,model,effort,usage,build,session_id,identity)
             VALUES(?1,?1,?2,?3,1,?4,'delivered','codex','本机','low',?5,'构建','供应商私有会话','不显示的账号')",
              params![attempt,task,member,at,json!({"delta":{"totalTokens":12,"inputTokens":8,"outputTokens":4}}).to_string()])?;
            event(db,"receipt",task,member,json!({"stage":"started","attempt_id":attempt,"action":"同名动作","item":{"type":"commandExecution"}}))?;
            event(db,"receipt",task,member,json!({"stage":"completed","attempt_id":attempt,"action":"同名动作","session":"供应商私有会话",
              "identity":"不显示的账号","item":{"type":"commandExecution","exitCode":code,"command":"读取本机输出","aggregatedOutput":"按唤醒原因分类"}}))?;
        }
        let receipt=|member|->Result<String>{Ok(db.query_row("SELECT id FROM events WHERE task_id=? AND kind='receipt' AND member_id=? ORDER BY seq DESC LIMIT 1",
           params![task,member],|r|r.get(0))?)};
        for n in [7,12] {
            event(db,"usage",task,"co-1",json!({"attempt_id":"first","usage":{"delta":{"totalTokens":n},"total":{"totalTokens":901}}}))?;
        }
        let secret=event(db,"receipt",task,"co-1",json!({"stage":"completed","attempt_id":"first","action":"私有记录",
             "item":{"type":"dynamicToolCall","tool":"e0_record_read","result":"成员私信不外传"}}))?;
        let notice=db::message(db,task,"","failure","等待处理",json!({}))?;
        db.execute("UPDATE tasks SET state='stopped' WHERE id=?",[task])?;
        Ok((receipt("ve-1")?,secret,notice))
    })?;
    let tasks = lab.query(json!({"kind":"tasks","task_id":task}))?;
    assert_eq!(tasks["tasks"][0]["status"], "已取消");
    assert_eq!(tasks["participants"].as_array().unwrap().len(), 2);
    assert_eq!(tasks["participants"][1]["role"], "ve");
    assert_eq!(tasks["usage"]["total_tokens"], 31);
    assert_eq!(tasks["original_message"]["id"], msg);
    assert_eq!(
        tasks["source_message"]["text"],
        "将定时唤醒和自主决定分别核对"
    );
    assert!(!tasks.to_string().contains("供应商私有会话"));
    assert_eq!(
        lab.query(json!({"kind":"network","group_id":"core"}))?["groups"][0]["members"]
            .as_array()
            .unwrap()
            .len(),
        7
    );
    assert_eq!(
        lab.query(json!({"kind":"notices"}))?["notices"][0]["message_id"],
        notice
    );
    let communication = lab.query(json!({"kind":"events","communication":true}))?;
    assert_eq!(communication["total"], 1);
    assert_eq!(communication["events"][0]["member_id"], "human");
    let selected = lab.query(
        json!({"kind":"events","object_type":"action","object_id":"同名动作","attempt_id":"first"}),
    )?;
    assert_eq!(selected["total"], 2);
    assert_eq!(selected["events"][0]["status"], "确认成功");
    assert_eq!(
        lab.query(json!({"kind":"events","query":"按唤醒原因分类"}))?["total"],
        2
    );
    assert_eq!(
        lab.query(json!({"kind":"events","query":"成员私信不外传"}))?["total"],
        0
    );
    let detail = lab.query(json!({"kind":"detail","event_id":other}))?;
    assert_eq!(detail["related"].as_array().unwrap().len(), 2);
    assert_eq!(detail["event"]["status"], "确认失败");
    assert_eq!(detail["independent_hash"], detail["event"]["hash"]);
    assert_eq!(
        detail["raw"]["data"]["item"]["aggregatedOutput"],
        "按唤醒原因分类"
    );
    assert!(!detail.to_string().contains("供应商私有会话"));
    assert!(!detail.to_string().contains("不显示的账号"));
    assert!(
        !lab.query(json!({"kind":"detail","event_id":secret}))?
            .to_string()
            .contains("成员私信不外传")
    );
    let original = lab.query(json!({"kind":"detail","event_id":receipt["receipt"]}))?;
    assert_eq!(original["message"]["text"], "将定时唤醒和自主决定分别核对");
    for object in ["flow", "task", "group", "action"] {
        let key = format!("{object}_id");
        let log = lab.query(
            json!({"kind":"events","object_type":object,"object_id":detail["event"][&key]}),
        )?;
        assert!(
            log["events"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v["id"] == other && v["hash"] == detail["event"]["hash"])
        );
    }
    let proof = lab.query(
        json!({"kind":"verify","object_type":"action","object_id":"同名动作","attempt_id":"first"}),
    )?;
    assert_eq!(proof["matched"], 2);
    assert_eq!(proof["different"], 0);
    Ok(())
}

#[test]
fn uncommitted_transactions_never_leak_and_annotations_only_advance_the_monitor_cursor()
-> Result<()> {
    let lab = Lab::new()?;
    let baseline = lab.query(json!({"kind":"events"}))?;
    let mut writer = db::open(&lab.store.root)?;
    let tx = writer.transaction()?;
    let pending = ingress::send(&tx, &json!({"text":"仍在事务中"}))?;
    let window = lab.query(json!({"kind":"events","query":"仍在事务中"}))?;
    assert_eq!(window["total"], 0);
    assert_eq!(window["cursor"], baseline["cursor"]);
    tx.commit()?;
    let after = observer::subscribe(
        &lab.store,
        &json!({"cursor":baseline["cursor"],"dataset":lab.store.dataset,"wait_ms":0,
        "disconnected_since":baseline["synced_at"]}),
    )?;
    assert!(after["cursor"].as_i64().unwrap() > baseline["cursor"].as_i64().unwrap());
    assert_eq!(after["gaps"][0]["unknown"], 0);
    assert!(after["gaps"][0]["recovered"].as_i64().unwrap() > 0);
    let committed = lab.query(json!({"kind":"events","after":baseline["cursor"],"limit":1}))?;
    assert_eq!(committed["events"][0]["id"], pending["receipt"]);
    assert_eq!(committed["has_more"], true);
    let before = lab.counts()?;
    let mut request = json!({"request_id":"观察一次","event_id":pending["receipt"],"kind":"correction","text":"条目时间待核对"});
    let note = observer::annotate(&lab.store, &request)?;
    assert_eq!(note, observer::annotate(&lab.store, &request)?);
    request["text"] = "同一请求号的不同正文".into();
    assert!(observer::annotate(&lab.store, &request).is_err());
    let notice = observer::subscribe(
        &lab.store,
        &json!({"cursor":after["cursor"],"note_cursor":after["note_cursor"],"dataset":lab.store.dataset,"wait_ms":0}),
    )?;
    assert_eq!(notice["cursor"], after["cursor"]);
    assert_eq!(notice["note_cursor"], 1);
    assert_eq!(
        lab.query(json!({"kind":"detail","event_id":pending["receipt"]}))?["annotations"],
        json!([note])
    );
    assert_eq!(lab.counts()?, before);
    Ok(())
}

#[test]
fn verify_recomputes_content_and_index_rebuild_never_restamps_the_original_proof() -> Result<()> {
    let lab = Lab::new()?;
    let receipt = lab.input("原始证据")?;
    let target = field(&receipt, "receipt");
    let task = field(&receipt, "task_id");
    let verify = || lab.query(json!({"kind":"verify","object_type":"task","object_id":task}));
    assert_eq!(verify()?["matched"], 2);
    // 故障注入仅针对这个测试新建的空白用户目录。
    let conn = db::open(&lab.store.root)?;
    conn.execute_batch("DROP TRIGGER immutable_event; DROP TRIGGER permanent_event;")?;
    conn.execute("UPDATE events SET data='{}' WHERE id=?", [target])?;
    assert_eq!(verify()?["different"], 1);
    let index = lab.store.root.join("observer/index.sqlite");
    fs::write(index, b"not a sqlite file")?;
    assert_eq!(verify()?["different"], 1);
    conn.execute("DELETE FROM events WHERE id=?", [target])?;
    let result = verify()?;
    assert_eq!(result["missing"], 1);
    assert_eq!(result["matched"], 1);
    let unknown = lab.query(json!({"kind":"detail","event_id":target}))?;
    assert_eq!(unknown["event"]["source"], "宿主未留存");
    assert_eq!(unknown["raw"], Value::Null);
    fs::remove_file(lab.store.root.join("observer/index.sqlite"))?;
    let rebuilt = verify()?;
    assert_eq!(rebuilt["missing"], 1);
    assert_eq!(rebuilt["gaps"][0]["unknown"], 1);
    fs::remove_file(lab.store.root.join("observer/archive.sqlite"))?;
    assert_eq!(verify()?["unverified"], 1);
    let archive = lab.store.root.join("observer/archive.sqlite");
    fs::write(&archive, b"unreadable independent archive")?;
    let unavailable = verify()?;
    assert_eq!(unavailable["archive_available"], false);
    assert_eq!(unavailable["unverified"], 1);
    assert!(
        observer::annotate(
            &lab.store,
            &json!({"event_id":target,"request_id":"t","kind":"note","text":"不得尝试覆盖原归档"})
        )
        .is_err()
    );
    assert_eq!(fs::read(&archive)?, b"unreadable independent archive");
    Ok(())
}

#[cfg(debug_assertions)]
#[test]
fn shutdown_and_lock_handoff_do_not_wait_for_a_monitor_long_poll() -> Result<()> {
    use anyhow::{Context, ensure};
    use e0d::ipc;
    use std::{
        io::BufReader,
        os::unix::net::UnixStream,
        path::Path,
        process::{Child, Command, Stdio},
        thread,
        time::{Duration, Instant},
    };
    struct Guard(Child);
    impl Drop for Guard {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let dir = tempfile::Builder::new()
        .prefix("e0-monitor-")
        .tempdir_in("/tmp")?;
    let home = dir.path().canonicalize()?;
    let root = home.join("store");
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let mut service = Guard(
        Command::new(env!("CARGO_BIN_EXE_e0d"))
            .arg("serve")
            .arg("--data")
            .arg(&root)
            .env_clear()
            .env("HOME", &home)
            .env("TMPDIR", &home)
            .env("CODEX_HOME", home.join("codex"))
            .env("PATH", std::env::var_os("PATH").context("没有工具路径")?)
            .env("E0_CODEX_BIN", fixtures.join("codex.cjs"))
            .env("E0_FIXTURE_LOG", home.join("calls.jsonl"))
            .stdin(Stdio::null())
            .spawn()?,
    );
    let ready = Instant::now() + Duration::from_secs(15);
    while !root.join("instance.json").is_file() {
        ensure!(
            service.0.try_wait()?.is_none() && Instant::now() < ready,
            "隔离服务未能启动"
        );
        thread::sleep(Duration::from_millis(20));
    }
    let post = |method: &str, data: Value| -> Result<BufReader<UnixStream>> {
        let mut socket = UnixStream::connect(root.join("e0.sock"))?;
        socket.set_read_timeout(Some(Duration::from_secs(5)))?;
        let mut reader = BufReader::new(socket.try_clone()?);
        let info: Value = serde_json::from_slice(&fs::read(root.join("instance.json"))?)?;
        ipc::send(&mut socket, &json!({"method":"hello","id":1,"params":info}))?;
        ensure!(
            ipc::receive(&mut reader)?.context("握手未返回")?["result"] == info,
            "握手失败"
        );
        ipc::send(&mut socket, &json!({"id":2,"method":method,"params":data}))?;
        Ok(reader)
    };
    // 宿主启动即预热一次。等到请求全部发出再订阅，观测读取不能额外启动核对或回合。
    let path = home.join("calls.jsonl");
    let warm = loop {
        let text = fs::read_to_string(&path).unwrap_or_default();
        if text.ends_with('\n') && text.lines().count() >= 5 {
            break text;
        }
        ensure!(Instant::now() < ready, "预热请求未到齐");
        thread::sleep(Duration::from_millis(20));
    };
    let requests = warm
        .lines()
        .map(serde_json::from_str::<Value>)
        .collect::<serde_json::Result<Vec<_>>>()?;
    assert_eq!(
        requests
            .iter()
            .map(|v| field(v, "method"))
            .collect::<Vec<_>>(),
        [
            "initialize",
            "initialized",
            "account/read",
            "account/rateLimits/read",
            "model/list"
        ]
    );
    let cursor = ipc::receive(&mut post(
        "view.read",
        json!({"scope":"monitor","kind":"network"}),
    )?)?
    .context("未返回快照")?;
    assert!(cursor["result"]["cursor"].is_number());
    let mut wait = post(
        "events.subscribe",
        json!({"scope":"monitor","dataset":cursor["result"]["dataset"],
       "cursor":cursor["result"]["cursor"],"wait_ms":12000}),
    )?;
    thread::sleep(Duration::from_millis(120));
    let until = Instant::now() + Duration::from_secs(4);
    let response = ipc::receive(&mut post("shutdown", json!({}))?)?.context("未收到关闭回执")?;
    assert_eq!(response["result"]["stopping"], true);
    while service.0.try_wait()?.is_none() {
        ensure!(Instant::now() < until, "长轮询阻塞了关闭");
        thread::sleep(Duration::from_millis(25));
    }
    assert!(!matches!(ipc::receive(&mut wait), Ok(Some(_))));
    let _lock = ipc::Owner::acquire(&root)?;
    assert_eq!(fs::read_to_string(path)?, warm, "观测订阅触发了客户端请求");
    Ok(())
}

#[test]
fn legacy_event_keeps_original_hash_and_matches_goal_filter() -> Result<()> {
    let lab = Lab::new()?;
    let digest=lab.store.write(|db| {
        let previous:String=db.query_row("SELECT hash FROM events ORDER BY seq DESC LIMIT 1",[],|r|r.get(0))?;
        let original=json!({"id":"old","at":1,"kind":"project.created","project_id":"old-id","flow_id":"","task_id":"",
            "group_id":"core","member_id":"co-1","action_id":"","attempt_id":"","cause":"","build":"old","corrects":"",
            "post_id":"","read_of":"","data":{"project_id":"old-id"},"prev_hash":previous});
        let hash=db::sha(serde_json::to_vec(&original)?);
        db.execute("INSERT INTO events(id,at,kind,goal_id,flow_id,task_id,group_id,member_id,action_id,attempt_id,cause,build,data,corrects,post_id,read_of,prev_hash,hash)
            VALUES('old',1,'project.created','old-id','','','core','co-1','','','','old',?,'','','',?,?)",params![original["data"].to_string(),previous,hash])?;
        event(db,"goal.pause","","human",json!({"goal_id":"old-id"}))?;
        Ok(hash)
    })?;
    let proof = lab.query(json!({"kind":"verify","goal_id":"old-id"}))?;
    assert_eq!(proof["matched"], 2);
    let detail = lab.query(json!({"kind":"detail","event_id":"old"}))?;
    assert_eq!(detail["raw"]["data"]["goal_id"], "old-id");
    assert_eq!(
        lab.store
            .read(|db| one(db, "SELECT hash,kind FROM events WHERE id='old'", []))?,
        json!({"hash":digest,"kind":"project.created"})
    );
    Ok(())
}

#[test]
fn monitor_sums_attempt_deltas_and_keeps_incomplete_costs_unknown() -> Result<()> {
    let lab = Lab::new()?;
    let root = lab.input("核算重试与子任务")?;
    let task = field(&root, "task_id");
    let child = lab.input("子任务")?;
    let sub = field(&child, "task_id");
    let plan = lab.input("订阅内用量")?;
    let included = field(&plan, "task_id");
    let missing = lab.input("没有费用回执")?;
    let unknown = field(&missing, "task_id");
    let at = now();
    lab.store.write(|db|{
        db.execute("UPDATE tasks SET parent_id=? WHERE id=?",params![task,sub])?;
        for (id,t) in [("a1",task),("a2",task),("a3",sub),("a4",unknown),("a5",included)] {
            db.execute("INSERT INTO attempts(id,job_id,task_id,member_id,rev,created_at,state,provider,model,effort,build)
                VALUES(?1,?1,?2,'co-1',1,?3,'done','claude','claude-opus-4-6','low','隔离')",params![id,t,at])?;
            if t==included || t==sub {
                event(db,"usage",t,"co-1",json!({"attempt_id":id,"usage":{"billing":"subscription","estimatedCostUSD":0.75,"delta":{"totalTokens":25,"inputTokens":20,"cachedInputTokens":0,"outputTokens":5}}}))?;
            }
            if t!=unknown && t!=included {
                for _ in 0..2{
                    event(db,"usage",t,"co-1",json!({"attempt_id":id,"usage":{"billing":"extra","estimatedCostUSD":0.25,"delta":{"totalTokens":5,"inputTokens":0,"cachedInputTokens":0,"outputTokens":5},"total":{"totalTokens":1200}}}))?;
                }
            }
            for step in ["started","completed"] {
                event(db,"receipt",t,"co-1",json!({"attempt_id":id,"action":"工具","stage":step,"item":{"type":"commandExecution"}}))?;
            }
        }
        Ok(())
    })?;
    let before = lab.counts()?;
    let page = lab.query(json!({"kind":"resources","from":at}))?;
    let rows = page["resources"].as_array().unwrap();
    assert_eq!(rows.len(), 3);
    let sub_row = rows.iter().find(|r| r["id"] == included).unwrap();
    assert_eq!(sub_row["tokens"], 25);
    assert_eq!(sub_row["subscription"], true);
    assert_eq!(sub_row["usd"], 0.000225);
    assert_eq!(sub_row["subscription_usd"], sub_row["usd"]);
    assert_eq!(sub_row["extra_usd"], 0.);
    let row = rows.iter().find(|r| r["id"] == task).unwrap();
    assert_eq!(row["actions"], 3);
    assert_eq!(row["tokens"], 55);
    assert_eq!(row["subscription"], false);
    assert!((row["usd"].as_f64().unwrap() - 0.000975).abs() < 1e-12);
    assert_eq!(row["subscription_usd"], 0.000225);
    assert_eq!(row["extra_usd"], 0.00075);
    let other = rows.iter().find(|r| r["id"] == unknown).unwrap();
    assert!(other["tokens"].is_null() && other["usd"].is_null());
    assert_eq!(
        lab.query(json!({"kind":"resources","from":now()+60_000}))?["resources"],
        json!([])
    );
    assert_eq!(
        lab.query(json!({"kind":"outputs"}))?["artifacts"],
        json!([])
    );
    assert_eq!(
        lab.query(json!({"kind":"lookup","query":"不存在"}))?["found"],
        json!([])
    );
    assert_eq!(before, lab.counts()?);
    Ok(())
}

#[test]
fn lookup_totals_count_all_matching_pages_and_only_shared_event_ids() -> Result<()> {
    let lab = Lab::new()?;
    let first = lab.input("整理原始材料")?;
    let task = field(&first, "task_id");
    lab.store.write(|db| {
        for i in 1..=4 {
            event(db, "group.message", task, "co-1",
                json!({"from_group":"core","to_group":"review","text":format!("复跑取样第{i}组")}))?;
        }
        // 仅在帖子编号匹配，不能把这一条也从两路结果的并集中减去。
        db.execute("INSERT INTO board_posts(id,goal_id,group_id,member_id,task_id,type,text,groups,refs,root_post,source_id,created_at)
            VALUES('复跑取样帖','','core','co-1',?,'discovery','报告摘要','[]','[]','','',?)", params![task, now()])?;
        event(db, "board.posted", task, "co-1", json!({"post_id":"复跑取样帖"}))?;
        Ok(())
    })?;
    let original = lab.counts()?;
    let args = json!({"kind":"lookup","query":"复跑取样","limit":2});
    let mut request = args.clone();
    let mut ids = std::collections::HashSet::new();
    for expected in [2, 2, 1] {
        let page = lab.query(request.clone())?;
        assert_eq!(page["total"], 5);
        assert_eq!(page["overlap"], 4);
        let rows = page["found"].as_array().unwrap();
        assert_eq!(rows.len(), expected);
        assert_eq!(page["has_more"], expected == 2);
        for row in rows {
            assert!(ids.insert(field(row, "id").to_owned()));
        }
        request["before"] = rows.last().unwrap()["seq"].clone();
    }
    let empty = lab.query(json!({"kind":"lookup","query":"复跑取样","to":1}))?;
    assert_eq!(empty["total"], 0);
    assert_eq!(empty["overlap"], 0);
    assert_eq!(original, lab.counts()?);
    Ok(())
}

#[path = "study/meter.rs"]
mod desktop;

#[test]
fn lookup_retained_handoffs_use_the_same_anchor_as_the_edge() -> Result<()> {
    let lab = Lab::new()?;
    let first = lab.input("核对移交材料")?;
    let task = field(&first, "task_id");
    lab.store.write(|db|{
        let note=json!({"from_group":"review","to_group":"core","message_id":"retention","kind":"group_retention",
            "text":"已交接的成果和复用工具"});
        db.execute("INSERT INTO handoffs(id,task_id,goal_id,sender,recipient,text,created_at,kind,source_job)
            VALUES('retention',?,'','review','co-1',?,?,'group_retention','')",params![task,note.to_string(),now()])?;
        event(db,"group.message",task,"host",note)?;
        Ok(())
    })?;
    let page = lab.query(json!({"kind":"lookup","query":"已交接的成果"}))?;
    let message = &page["found"][0];
    assert_eq!(message["message_id"], "retention");
    assert_eq!(message["text"], "已交接的成果和复用工具");
    let edge = lab.query(
        json!({"kind":"edge","source":"review","target":"core","message_id":message["message_id"]}),
    )?;
    assert_eq!(edge["messages"][0]["id"], message["message_id"]);
    Ok(())
}
