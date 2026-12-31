//! 只在能把 Codex 固定到离线替身的构建里运行。使用真实服务、文件锁、套接字与调度线程。
#![cfg(debug_assertions)]

#[path = "fixtures/approval.rs"]
mod approval;
use anyhow::{Context, Result, bail, ensure};
use e0d::{
    db::{field, id, now, one, query, required},
    ipc,
};
use rusqlite::{Connection, OpenFlags, params};
use serde_json::{Value, json};
use std::{
    fs,
    io::BufReader,
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

fn until(label: &str, mut ready: impl FnMut() -> Result<bool>) -> Result<()> {
    let end = Instant::now() + Duration::from_secs(20);
    while !ready()? {
        ensure!(Instant::now() < end, "等待超时，{label}");
        thread::sleep(Duration::from_millis(40))
    }
    Ok(())
}

struct Service {
    _dir: tempfile::TempDir,
    home: PathBuf,
    root: PathBuf,
    child: Option<Child>,
}

impl Service {
    fn start() -> Result<Self> {
        let dir = tempfile::Builder::new()
            .prefix("e0-recovery-")
            .tempdir_in(option_env!("E0_REPLAY_TMP").unwrap_or("/tmp"))?;
        let home = dir.path().canonicalize()?;
        let root = home.join("store");
        fs::create_dir(home.join("codex"))?;
        fs::write(home.join("plan.md"), "初始版本")?;
        let mut s = Self {
            _dir: dir,
            home,
            root,
            child: None,
        };
        s.launch()?;
        Ok(s)
    }
    fn launch(&mut self) -> Result<()> {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        self.child = Some(
            Command::new(env!("CARGO_BIN_EXE_e0d"))
                .arg("serve")
                .arg("--data")
                .arg(&self.root)
                .arg("--plan")
                .arg(self.home.join("plan.md"))
                .env_clear()
                .env("PATH", std::env::var_os("PATH").context("缺少工具路径")?)
                .env("HOME", &self.home)
                .env("TMPDIR", &self.home)
                .env("CODEX_HOME", self.home.join("codex"))
                .env("CODEX_SQLITE_HOME", self.home.join("codex-sqlite"))
                .env("E0_CODEX_BIN", fixtures.join("codex.cjs"))
                .env("E0_FIXTURE_MODULE", fixtures.join("recovery.cjs"))
                .env("E0_FIXTURE_LOG", self.home.join("requests.jsonl"))
                .env("E0_TEST_GATES", &self.home)
                .stdin(Stdio::null())
                .spawn()?,
        );
        until("后台握手", || {
            ensure!(
                self.child.as_mut().unwrap().try_wait()?.is_none(),
                "服务意外退出"
            );
            Ok(self.rpc("status", json!({})).is_ok())
        })
    }
    fn stop(&mut self) -> Result<()> {
        self.rpc("shutdown", json!({}))?;
        until("停止后台", || {
            Ok(self.child.as_mut().unwrap().try_wait()?.is_some())
        })?;
        self.child = None;
        // 每个隔离库在后台退出后核对全部任务，也覆盖更换修订、重复控制及恢复。
        let counts = one(&self.db()?, "WITH endings AS (
            SELECT task_id,seq,json_extract(data,'$.rev') rev,
              CASE kind WHEN 'task.completed' THEN 'done' ELSE substr(kind,6) END state
            FROM events WHERE kind IN ('task.completed','task.failed','task.stopped','task.unknown'))
            SELECT (SELECT count(*) FROM tasks t LEFT JOIN endings e
              ON e.seq=(SELECT max(seq) FROM endings WHERE task_id=t.id)
              WHERE (t.state IN ('done','failed','stopped','unknown') AND e.rev IS NOT t.rev)
                 OR (e.rev=t.rev AND e.state<>t.state)) mismatched,
              (SELECT count(*) FROM (SELECT task_id,rev FROM endings GROUP BY task_id,rev HAVING count(*)>1)) duplicate", [])?;
        assert_eq!(counts, json!({"mismatched":0,"duplicate":0}));
        Ok(())
    }
    fn crash(&mut self) -> Result<()> {
        let mut child = self.child.take().unwrap();
        let kill = child.kill();
        let status = child.wait()?;
        kill?;
        ensure!(!status.success(), "未中断目标进程");
        Ok(())
    }
    fn db(&self) -> Result<Connection> {
        Ok(Connection::open_with_flags(
            self.root.join("e0.sqlite"),
            OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?)
    }
    fn rpc(&self, method: &str, p: Value) -> Result<Value> {
        let info: Value = serde_json::from_slice(&fs::read(self.root.join("instance.json"))?)?;
        let mut socket = UnixStream::connect(self.root.join("e0.sock"))?;
        socket.set_read_timeout(Some(Duration::from_secs(15)))?;
        let mut reader = BufReader::new(socket.try_clone()?);
        ipc::send(&mut socket, &json!({"id":1,"method":"hello","params":info}))?;
        ensure!(
            ipc::receive(&mut reader)?.context("握手中断")?["result"] == info,
            "实例不匹配"
        );
        ipc::send(&mut socket, &json!({"id":2,"method":method,"params":p}))?;
        let response = ipc::receive(&mut reader)?.context("缺少应答")?;
        if let Some(err) = response["error"].as_str() {
            bail!("{err}")
        }
        Ok(response["result"].clone())
    }
    fn calls(&self, method: &str) -> Result<Vec<Value>> {
        let log = self.home.join("requests.jsonl");
        if !log.exists() {
            return Ok(Vec::new());
        }
        let rows = fs::read_to_string(log)?;
        let mut requests = Vec::new();
        for row in rows
            .split_inclusive('\n')
            .filter(|line| line.ends_with('\n'))
        {
            let req: Value = serde_json::from_str(row)?;
            if req["method"] == method {
                requests.push(req["params"].clone())
            } else if req["id"] == method {
                requests.push(req["result"].clone())
            }
        }
        Ok(requests)
    }
    fn send(&self, goal: &str, text: &str) -> Result<String> {
        let r = self.rpc(
            "message.send",
            json!({"request_id":id("Q"),"goal_id":goal,"text":text,"media":[]}),
        )?;
        ensure!(r["status"] == "已收件", "消息未受理");
        Ok(required(&r, "task_id")?.into())
    }
    fn signed_grant(&self, p: Value) -> Result<Value> {
        let db = e0d::db::open(&self.root)?;
        approval::seed(&db)?;
        let pending = self.rpc("work.control", p)?;
        if pending["pending"] == true {
            return self.rpc("approval.confirm", approval::sign(&db, &pending)?);
        }
        Ok(pending)
    }
    fn control(&self, action: &str, key: &str, rev: i64) -> Result<Value> {
        self.rpc(
            "work.control",
            json!({"request_id":id("C"),"action":action,"id":key,"rev":rev}),
        )
    }
    fn wait(&self, task: &str, state: &str) -> Result<Value> {
        let db = self.db()?;
        let mut t = Value::Null;
        until(&format!("任务转为{state}"), || {
            t = one(&db, "SELECT * FROM tasks WHERE id=?", [task])?;
            if field(&t, "state") != state
                && !(state == "done" && t["progress"] == "还在跟进")
                && matches!(
                    field(&t, "state"),
                    "failed" | "unknown" | "waiting" | "stopped"
                )
            {
                bail!("等待{state}，实际{}，{}", t["state"], t["progress"])
            }
            Ok(t["state"] == state
                && (!matches!(state, "done" | "unknown" | "stopped") || t["cleaned"] == 1))
        })?;
        Ok(t)
    }
    fn goal(&self) -> Result<String> {
        let task = self.send("", "开始目标")?;
        Ok(required(&self.wait(&task, "done")?, "goal_id")?.into())
    }
    fn wait_for_receipts(&self, root: &str, n: i64) -> Result<()> {
        let db = self.db()?;
        until("所有关联成员进入执行", || {
            Ok(db.query_row(
            "SELECT count(DISTINCT e.attempt_id) FROM events e JOIN tasks t ON t.id=e.task_id
            WHERE t.snapshot=? AND e.kind='receipt' AND json_extract(e.data,'$.item.type')='commandExecution'",
            [root],|r|r.get::<_,i64>(0))?==n)
        })
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[test]
fn crash_before_dispatch_reclaims_only_the_unissued_attempt() -> Result<()> {
    let mut s = Service::start()?;
    until("启动后完成后台核对", || {
        Ok(s.rpc("models.list", json!({"provider":"codex"}))?["checked_at"].is_number())
    })?;
    let prior = s.calls("account/read")?.len();
    fs::write(s.home.join("发出前暂停"), "")?;
    let p = json!({"request_id":id("Q"),"text":"准备发送","media":[],"goal_id":""});
    let r = s.rpc("message.send", p.clone())?;
    let task = required(&r, "task_id")?;
    until("读取账号时尚未发出", || {
        Ok(s.calls("account/read")?.len() == prior + 1)
    })?;
    assert!(s.calls("turn/start")?.is_empty());
    s.crash()?;
    fs::remove_file(s.home.join("发出前暂停"))?;
    s.launch()?;
    assert_eq!(s.rpc("message.send", p)?, r);
    s.wait(task, "done")?;
    let attempts = query(
        &s.db()?,
        "SELECT id,prior,state FROM attempts WHERE task_id=? ORDER BY rowid",
        [task],
    )?;
    assert_eq!(attempts.len(), 2);
    assert_eq!(attempts[0]["state"], "unissued");
    assert_eq!(attempts[1]["state"], "delivered");
    assert_eq!(attempts[1]["prior"], attempts[0]["id"]);
    assert_eq!(s.calls("turn/start")?.len(), 1);
    s.stop()
}

#[test]
fn crash_after_dispatch_never_repeats_the_effect_or_receipt() -> Result<()> {
    let mut s = Service::start()?;
    let p = json!({"request_id":id("Q"),"text":"已发出后失联","media":[],"goal_id":""});
    let r = s.rpc("message.send", p.clone())?;
    let task = required(&r, "task_id")?;
    s.wait_for_receipts(task, 1)?;
    let status = s.rpc("status", json!({}))?;
    let cursor = &status["cursor"];
    s.crash()?;
    for _ in 0..2 {
        s.launch()?;
        assert_eq!(s.rpc("message.send", p.clone())?, r);
        let mut other = p.clone();
        other["text"] = json!("同号不同内容");
        assert!(s.rpc("message.send", other).is_err());
        s.wait(task, "unknown")?;
        let events = s.rpc(
            "events.subscribe",
            json!({"cursor":cursor,"dataset":status["dataset"]}),
        )?;
        let rows = events["events"].as_array().unwrap();
        assert_eq!(
            rows.iter()
                .filter(|e| e["kind"] == "turn.unknown" && e["task_id"] == task)
                .count(),
            1
        );
        let db = s.db()?;
        let a = one(
            &db,
            "SELECT state,session_id,turn_id FROM attempts WHERE task_id=?",
            [task],
        )?;
        assert_eq!(a["state"], "unknown");
        assert!(!field(&a, "turn_id").is_empty());
        assert_eq!(
            one(
                &db,
                "SELECT count(*) n FROM attempts WHERE task_id=?",
                [task]
            )?["n"],
            1
        );
        assert_eq!(
            one(
                &db,
                "SELECT count(*) n FROM messages WHERE task_id=? AND kind='failure'",
                [task]
            )?["n"],
            1
        );
        assert_eq!(
            one(
                &db,
                "SELECT count(*) n FROM messages WHERE task_id=? AND role='core'",
                [task]
            )?["n"],
            0
        );
        assert_eq!(s.calls("turn/start")?.len(), 1);
        drop(db);
        s.stop()?;
    }
    s.launch()?;
    let fresh = s.send("", "新问题")?;
    s.wait(&fresh, "done")?;
    assert_eq!(s.calls("turn/start")?.len(), 2);
    s.stop()
}

#[test]
fn live_correction_replaces_media_and_reaches_only_the_intended_recipient() -> Result<()> {
    let mut s = Service::start()?;
    let stage = |name: &str, mime: &str, data: &str| -> Result<String> {
        let m = s.rpc("media.stage", json!({"name":name,"type":mime,"data":data}))?;
        Ok(required(&m, "id")?.into())
    };
    let old = stage(
        "初版.gif",
        "image/gif",
        "R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw==",
    )?;
    let raw = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+/2yQAAAAASUVORK5CYII=";
    let image = stage("修订.png", "image/png", raw)?;
    let audio = stage(
        "说明.wav",
        "audio/wav",
        "UklGRiQAAABXQVZFZm10IBAAAAABAAEAQB8AAEAfAAABAAgAZGF0YQAAAAA=",
    )?;
    let initial = s.rpc(
        "message.send",
        json!({"request_id":id("Q"),"goal_id":"","text":"核对原件","media":[old]}),
    )?;
    let task = required(&initial, "task_id")?;
    s.wait_for_receipts(task, 1)?;
    let correction = json!({"request_id":id("Q"),"goal_id":"","text":"改用新附件","task_id":task,
        "reply_to":initial["message_id"],"media":[image,audio]});
    let receipt = s.rpc("message.send", correction.clone())?;
    assert_eq!(receipt["task_id"], task);
    assert_ne!(receipt["message_id"], initial["message_id"]);
    assert_eq!(s.rpc("message.send", correction)?, receipt);
    let t = s.wait(task, "done")?;
    assert_eq!(t["rev"], 2);
    assert_eq!(t["source"], receipt["message_id"]);
    let db = s.db()?;
    let steps = query(
        &db,
        "SELECT kind FROM events WHERE task_id=? AND kind LIKE 'basis.%' ORDER BY seq",
        [task],
    )?;
    assert_eq!(
        json!(steps),
        json!([{"kind":"basis.invalidated"},{"kind":"basis.received"},{"kind":"basis.reconsidered"}])
    );
    let replies = query(
        &db,
        "SELECT text,member_id,reply_to FROM messages WHERE task_id=? AND role='core'",
        [task],
    )?;
    assert_eq!(
        json!(replies),
        json!([{"text":"按新附件重验","member_id":"co-1","reply_to":receipt["message_id"]}])
    );
    assert_eq!(
        one(
            &db,
            "SELECT count(*) n FROM handoffs WHERE task_id=? AND sender='re-1' AND recipient='co-1'",
            [task]
        )?["n"],
        1
    );
    assert_eq!(
        one(&db, "SELECT status FROM media WHERE id=?", [&audio])?["status"],
        "元数据已交给模型"
    );
    for id in [&old, &image] {
        assert_eq!(
            one(&db, "SELECT status FROM media WHERE id=?", [id])?["status"],
            "已交给模型"
        );
    }
    let turns = s.calls("turn/start")?;
    assert_eq!(turns.len(), 5);
    assert_eq!(
        one(
            &db,
            "SELECT count(*) n FROM jobs WHERE task_id=? AND kind='feedback'",
            [&task]
        )?["n"],
        0
    );
    assert!(field(&turns[0]["input"][1], "url").starts_with("data:image/gif;"));
    for turn in &turns[1..=2] {
        assert_eq!(turn["input"].as_array().unwrap().len(), 2);
        assert_eq!(
            turn["input"][1]["url"],
            format!("data:image/png;base64,{raw}")
        );
    }
    assert!(field(&turns[1]["input"][0], "text").contains(&audio));
    assert!(!turns[1].to_string().contains("UklGRiQAAABXQVZF"));
    assert!(!field(&turns[2]["input"][0], "text").contains(&audio));
    for turn in &turns[3..] {
        assert!(!turn.to_string().contains("data:image/gif;"));
    }
    let interrupts = s.calls("turn/interrupt")?;
    assert_eq!(interrupts.len(), 2);
    assert_eq!(
        interrupts[0]["turnId"],
        one(
            &db,
            "SELECT turn_id FROM attempts WHERE task_id=? AND rev=1",
            [task]
        )?["turn_id"]
    );
    let stream = s.rpc("events.subscribe", json!({"cursor":0,"offset":0}))?;
    let deltas = stream["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["kind"] == "delta" && e["task_id"] == task)
        .map(|e| field(&e["data"], "delta"))
        .collect::<Vec<_>>();
    assert!(
        !deltas.contains(&"旧材料迟到的答复"),
        "已失效答复仍传入订阅，{deltas:?}"
    );
    s.stop()
}

fn active_tree(s: &Service, goal: &str) -> Result<(String, String)> {
    let task = s.send(goal, "派发并行核对")?;
    s.wait_for_receipts(&task, 3)?;
    let db = s.db()?;
    let child = one(&db, "SELECT id FROM tasks WHERE parent_id=?", [&task])?;
    let child = required(&child, "id")?.to_owned();
    assert_eq!(
        one(
            &db,
            "SELECT count(*) n FROM jobs WHERE task_id IN (?,?) AND state='running'",
            [&task, &child]
        )?["n"],
        3
    );
    Ok((task, child))
}

#[test]
fn stop_or_terminate_interrupts_each_active_turn_in_the_tree_only() -> Result<()> {
    let mut s = Service::start()?;
    let goal = s.goal()?;
    let other = s.send("", "独立长任务")?;
    s.wait_for_receipts(&other, 1)?;
    for (index, action) in ["stop", "terminate"].iter().enumerate() {
        let (task, child) = active_tree(&s, &goal)?;
        let db = s.db()?;
        let prior = query(
            &db,
            "SELECT session_id,turn_id FROM attempts WHERE task_id IN (?,?)",
            [&task, &child],
        )?;
        let key = if *action == "stop" { &task } else { &goal };
        let control = json!({"request_id":id("control"),"action":action,"id":key,"rev":1});
        let response = s.rpc("work.control", control.clone())?;
        assert_eq!(s.rpc("work.control", control)?, response);
        s.wait(&task, "stopped")?;
        s.wait(&child, "stopped")?;
        for id in [&task, &child] {
            assert_eq!(
                query(
                    &db,
                    "SELECT kind FROM events WHERE task_id=? AND kind IN ('task.stopped','task.failed')",
                    [id]
                )?,
                [json!({"kind":"task.stopped"})]
            );
        }
        let interrupts = s.calls("turn/interrupt")?;
        assert_eq!(interrupts.len(), 4 * (index + 1));
        for a in prior {
            assert_eq!(
                interrupts
                    .iter()
                    .filter(|i| i["threadId"] == a["session_id"] && i["turnId"] == a["turn_id"])
                    .count(),
                1
            );
        }
        assert_eq!(
            one(
                &db,
                "SELECT count(*) n FROM messages WHERE task_id IN (?,?) AND role='core'",
                [&task, &child]
            )?["n"],
            0
        );
        assert_eq!(
            one(&db, "SELECT state FROM tasks WHERE id=?", [&other])?["state"],
            "running"
        );
    }
    s.control("stop", &other, 1)?;
    s.wait(&other, "stopped")?;
    let n = s.calls("turn/start")?.len();
    s.stop()?;
    s.launch()?;
    assert!(s.control("resume", &goal, 2).is_err());
    assert!(s.send(&goal, "终止后不能续接").is_err());
    assert_eq!(s.calls("turn/start")?.len(), n);
    assert_eq!(s.rpc("status", json!({}))?["queued"], 0);
    s.stop()
}

#[test]
fn shrinking_live_grants_uses_new_profile_for_all_reconsidered_turns() -> Result<()> {
    let mut s = Service::start()?;
    let goal = s.goal()?;
    let extra = s.home.join("allowed");
    fs::create_dir(&extra)?;
    let grant = |rev, open| {
        s.signed_grant(json!({
            "id":goal,"request_id":id("G"),"action":"grant","rev":rev,
            "grant":{"roots":if open{vec![extra.clone()]}else{vec![]}}
        }))
    };
    grant(1, true)?;
    let task = s.send(&goal, "检查授权甲")?;
    s.wait_for_receipts(&task, 1)?;
    let child = s.send(&goal, "检查授权乙")?;
    s.wait_for_receipts(&child, 1)?;
    grant(2, false)?;
    let db = s.db()?;
    for key in [&task, &child] {
        let t = s.wait(key, "done")?;
        assert_eq!(t["rev"], 2);
        let events = query(
            &db,
            "SELECT kind FROM events WHERE task_id=? AND kind LIKE 'basis.%' ORDER BY seq",
            [key],
        )?;
        assert_eq!(events.len(), 3);
        let answer = one(
            &db,
            "SELECT count(*) n FROM attempts WHERE task_id=? AND rev=2 AND state='delivered'",
            [key],
        )?;
        assert!(answer["n"].as_i64().unwrap() > 0);
    }
    let interrupted = s.calls("turn/interrupt")?;
    // 两次成功委派和两次授权收窄各中断对应回合一次。
    assert_eq!(interrupted.len(), 6);
    let denied = s.calls("late-dispatch")?;
    assert_eq!(denied.len(), 2);
    assert!(denied.iter().all(|r| r["success"] == false));
    assert_eq!(
        one(
            &db,
            "SELECT count(*) n FROM tasks WHERE title='已失效的追加任务'",
            []
        )?["n"],
        0
    );
    let mut sessions = s.calls("thread/start")?;
    sessions.extend(s.calls("thread/resume")?);
    let turns = s.calls("turn/start")?;
    let mut broad = 0;
    let mut resumed = 0;
    for turn in turns {
        let profile = sessions
            .iter()
            .find(|session| session["fixtureSandbox"]["hash"] == turn["fixtureSandbox"]["hash"])
            .context("回合未绑定本次授权")?;
        let permission = &profile["fixtureSandbox"];
        let text = field(&turn["input"][0], "text");
        assert_eq!(turn["approvalPolicy"], "never");
        // 成员始终联网，授权收窄只影响目录。
        assert_eq!(permission["network"]["enabled"], true);
        let access = &permission["filesystem"][extra.to_str().unwrap()];
        assert_ne!(access, "write");
        let open = access == "read";
        assert_eq!(permission["filesystem"][s.root.to_str().unwrap()], "deny");
        if text.contains("授权已收窄") {
            resumed += 1;
            assert!(!open);
        } else if text.contains("本次输入\n接手所委派") && !text.contains("收窄后重验")
        {
            assert!(open);
            broad += 1;
        } else {
            assert!(!open);
        }
    }
    assert_eq!(broad, 2);
    assert!(resumed >= 2);
    s.stop()
}

#[test]
fn paused_goal_allows_discussion_but_defers_queued_work_until_resume() -> Result<()> {
    let mut s = Service::start()?;
    let goal = s.goal()?;
    let parent = s.send(&goal, "在途排队")?;
    s.wait_for_receipts(&parent, 1)?;
    s.rpc(
        "work.control",
        json!({"request_id":id("C"),"action":"pause","id":goal,"rev":1,"reason":"等待新材料核对"}),
    )?;
    fs::write(s.home.join("安全停下"), "")?;
    s.wait(&parent, "done")?;
    let discussion = s.send(&goal, "暂停中的讨论")?;
    s.wait(&discussion, "done")?;
    assert!(
        s.calls("turn/start")?.last().unwrap()["input"][0]["text"]
            .as_str()
            .unwrap()
            .contains("等待新材料核对")
    );
    let t = one(
        &s.db()?,
        "SELECT id,state FROM tasks WHERE parent_id=?",
        [&parent],
    )?;
    assert_eq!(t["state"], "queued");
    assert_eq!(
        one(
            &s.db()?,
            "SELECT count(*) n FROM tasks WHERE parent_id=?",
            [&discussion]
        )?["n"],
        0
    );
    let child = required(&t, "id")?;
    let n = s.calls("turn/start")?.len();
    s.stop()?;
    s.launch()?;
    assert_eq!(s.rpc("status", json!({}))?["queued"], 1);
    assert!(s.control("resume", &goal, 1).is_err());
    s.control("resume", &goal, 2)?;
    s.wait(child, "done")?;
    assert_eq!(s.calls("turn/start")?.len(), n + 1);
    s.stop()
}

#[test]
fn offline_timer_waits_for_resume_and_is_delivered_exactly_once() -> Result<()> {
    let mut s = Service::start()?;
    s.control("follow.pause", "", 0)?;
    let task = s.send("", "1 秒后提醒我恢复后核对")?;
    s.wait(&task, "done")?;
    let reminder = one(
        &s.db()?,
        "SELECT id,due_at FROM follows WHERE kind='reminder'",
        [],
    )?;
    let due = reminder["due_at"].as_i64().unwrap();
    let other = s.send("", "暂停后仍可沟通")?;
    s.wait(&other, "done")?;
    s.stop()?;
    until("提醒到期", || Ok(now() > due))?;
    s.launch()?;
    assert_eq!(
        one(
            &s.db()?,
            "SELECT count(*) n FROM messages WHERE kind='reminder'",
            []
        )?["n"],
        0
    );
    let control = json!({"action":"follow.resume","id":"","request_id":id("F")});
    s.rpc("work.control", control.clone())?;
    // 到期前后不保留订阅连接。只按通知和原消息核对后台交付。
    let db = s.db()?;
    until("后台发送过期提醒", || {
        Ok(one(
            &db,
            "SELECT count(*) n FROM messages WHERE kind='reminder'",
            [],
        )?["n"]
            == 1)
    })?;
    let notices = s.rpc("notices.pending", json!({}))?;
    let pending = notices.as_array().unwrap();
    assert_eq!(pending.len(), 3);
    for (answer, expected) in pending.iter().zip([&task, &other]) {
        assert_eq!(answer["kind"], "answer");
        assert_eq!(
            one(
                &db,
                "SELECT task_id FROM messages WHERE id=?",
                [required(answer, "message_id")?]
            )?["task_id"],
            *expected
        );
        let receipt = json!({"message_id":answer["message_id"],"receipt":"visible"});
        assert_eq!(s.rpc("notice.receipt", receipt.clone())?["claimed"], true);
        assert_eq!(s.rpc("notice.receipt", receipt)?["claimed"], false);
    }
    let notice = &notices[2];
    assert_eq!(notice["text"], "恢复后核对");
    assert_eq!(notice["kind"], "reminder");
    assert_eq!(
        one(&db, "SELECT follow_id FROM tasks WHERE origin='timer'", [])?["follow_id"],
        reminder["id"]
    );
    s.rpc(
        "notice.receipt",
        json!({"message_id":notice["message_id"],"receipt":"notified"}),
    )?;
    drop(db);
    s.stop()?;
    s.launch()?;
    s.rpc("work.control", control)?;
    assert_eq!(s.rpc("notices.pending", json!({}))?, json!([]));
    assert_eq!(
        one(
            &s.db()?,
            "SELECT count(*) n FROM messages WHERE kind='reminder'",
            []
        )?["n"],
        1
    );
    assert_eq!(
        one(&s.db()?, "SELECT generation FROM settings", [])?["generation"],
        2
    );
    assert_eq!(s.calls("turn/start")?.len(), 1);
    s.stop()
}

fn watch(s: &Service) -> Result<Value> {
    one(&s.db()?, "SELECT * FROM follows WHERE kind='watch'", [])
}
fn watched(s: &Service, baseline: &str) -> Result<()> {
    until("最新关注基线", || {
        let row = watch(s)?;
        ensure!(row["state"] == "active", "关注不可用，{}", row["error"]);
        Ok(row["baseline"] == baseline && row["pending"] == "")
    })
}
fn start_watch(s: &Service) -> Result<()> {
    let task = s.send("", "关注方案：哪些判断需要重验")?;
    s.wait(&task, "done")?;
    let db = s.db()?;
    let card = one(&db, "SELECT * FROM decisions WHERE task_id=?", [&task])?;
    assert_eq!(card["kind"], "proposal");
    assert_eq!(card["state"], "pending");
    assert!(s.calls("turn/start")?.is_empty());
    assert_eq!(one(&db, "SELECT count(*) n FROM follows", [])?["n"], 0);
    s.signed_grant(
        json!({"action":"approve","request_id":id("C"),"id":required(&card,"id")?,"rev":1}),
    )?;
    watched(s, "初始版本")
}
fn waiting_watch(s: &Service, body: &str) -> Result<String> {
    fs::write(s.home.join("plan.md"), body)?;
    until("复核已领取", || Ok(watch(s)?["observed"] == body))?;
    let pending = required(&watch(s)?, "pending")?.to_owned();
    s.wait_for_receipts(&pending, 1)?;
    Ok(pending)
}

#[test]
fn in_flight_watch_rechecks_before_delivery_and_cannot_revive_after_revoke() -> Result<()> {
    let mut s = Service::start()?;
    start_watch(&s)?;
    let plan = s.home.join("plan.md");
    let old = waiting_watch(&s, "过期版本")?;
    fs::write(&plan, "最新版本")?;
    fs::write(s.home.join("允许旧版返回"), "")?;
    watched(&s, "最新版本")?;
    let db = s.db()?;
    assert_eq!(
        one(
            &db,
            "SELECT count(*) n FROM events WHERE task_id=? AND kind='watch.stale'",
            [&old]
        )?["n"],
        1
    );
    assert_eq!(
        one(
            &db,
            "SELECT count(*) n FROM messages WHERE task_id=?",
            [old]
        )?["n"],
        0
    );
    let pending = waiting_watch(&s, "等待撤销")?;
    let f = watch(&s)?;
    let key = required(&f, "id")?;
    s.control("follow.revoke", key, f["rev"].as_i64().unwrap())?;
    s.wait(&pending, "stopped")?;
    let f = watch(&s)?;
    assert_eq!(f["state"], "revoked");
    for k in ["baseline", "observed", "pending"] {
        assert_eq!(f[k], "");
    }
    let replies = query(
        &db,
        "SELECT m.text FROM messages m JOIN tasks t ON t.id=m.task_id WHERE t.origin='watch' ORDER BY m.seq",
        [],
    )?;
    assert_eq!(
        json!(replies),
        json!([{"text":"复核 初始版本"},{"text":"复核 最新版本"}])
    );
    assert_eq!(s.calls("turn/interrupt")?.len(), 1);
    drop(db);
    s.stop()?;
    fs::write(&plan, "撤销后的内容")?;
    s.launch()?;
    assert!(
        s.control("follow.resume", key, f["rev"].as_i64().unwrap())
            .is_err()
    );
    assert_eq!(watch(&s)?["state"], "revoked");
    assert_eq!(s.calls("turn/start")?.len(), 4);
    s.stop()
}

#[test]
fn watch_pause_failure_resume_and_silence_preserve_the_last_confirmed_baseline() -> Result<()> {
    let mut s = Service::start()?;
    start_watch(&s)?;
    s.control("follow.pause", "", 0)?;
    let plan = s.home.join("plan.md");
    fs::write(&plan, "无关变化")?;
    s.stop()?;
    s.launch()?;
    assert_eq!(watch(&s)?["baseline"], "初始版本");
    assert_eq!(s.calls("turn/start")?.len(), 1);
    s.control("follow.resume", "", 0)?;
    watched(&s, "无关变化")?;
    fs::remove_file(&plan)?;
    until("原件缺失后停止复核", || {
        Ok(watch(&s)?["state"] == "failed")
    })?;
    let f = watch(&s)?;
    assert_eq!(f["baseline"], "无关变化");
    assert_eq!(f["pending"], "");
    assert!(!field(&f, "error").is_empty());
    assert_eq!(s.calls("turn/start")?.len(), 2);
    fs::write(&plan, "修复后的版本")?;
    s.control(
        "follow.resume",
        required(&f, "id")?,
        f["rev"].as_i64().unwrap(),
    )?;
    watched(&s, "修复后的版本")?;
    let db = s.db()?;
    let statuses = query(
        &db,
        "SELECT m.kind FROM messages m JOIN tasks t ON t.id=m.task_id WHERE t.origin='watch' ORDER BY m.seq",
        [],
    )?;
    assert_eq!(
        json!(statuses),
        json!([{"kind":"answer"},{"kind":"failure"},{"kind":"answer"}])
    );
    let prompts = s.calls("turn/start")?;
    assert_eq!(prompts.len(), 3);
    let input = field(&prompts[2]["input"][0], "text");
    assert!(input.contains("\"上次核对\":\"无关变化\""));
    assert!(!input.contains("不应交付的复核结果"));
    assert_eq!(
        one(
            &db,
            "SELECT count(*) n FROM tasks WHERE origin='watch' AND state='failed' AND cleaned=0",
            []
        )?["n"],
        0
    );
    // 关注是此协调者的首次原生回合，后续人类对话仍需拿到完整协作操作。
    s.goal()?;
    s.stop()
}

#[test]
fn crash_of_parallel_turns_classifies_each_unknown_external_effect() -> Result<()> {
    let mut s = Service::start()?;
    let goal = s.goal()?;
    let (task, child) = active_tree(&s, &goal)?;
    let n = s.calls("turn/start")?.len();
    s.crash()?;
    s.launch()?;
    s.wait(&task, "unknown")?;
    s.wait(&child, "unknown")?;
    let db = s.db()?;
    let states = query(
        &db,
        "SELECT j.member_id,j.state job,a.state attempt,
        (SELECT count(*) FROM events e WHERE e.kind='turn.unknown' AND e.attempt_id=a.id) marked
        FROM jobs j JOIN attempts a ON a.job_id=j.id WHERE j.task_id IN (?,?) ORDER BY j.rowid",
        params![task, child],
    )?;
    assert_eq!(states.len(), 4);
    assert_eq!(
        states[0],
        json!({"member_id":"co-1","job":"done","attempt":"delivered","marked":0})
    );
    let states = &states[1..];
    assert!(
        states
            .iter()
            .all(|s| s["job"] == "unknown" && s["attempt"] == "unknown" && s["marked"] == 1),
        "重启后仍有未归档回合，{}",
        json!(states)
    );
    assert_eq!(s.calls("turn/start")?.len(), n);
    s.stop()
}

fn quota_siblings(blocked: &str, other: &str) -> Result<()> {
    let mut s = Service::start()?;
    let task = s.send(
        "",
        if blocked == "co-1" {
            "产出者额度等待"
        } else {
            "检查者额度等待"
        },
    )?;
    s.wait_for_receipts(&task, 2)?;
    let db = s.db()?;
    fs::write(s.home.join("模拟额度耗尽"), "")?;
    let state = |member: &str| {
        one(&db,"SELECT a.state,j.retry_at,j.state job_state FROM attempts a JOIN jobs j ON j.id=a.job_id
        WHERE a.task_id=? AND a.member_id=? AND j.kind<>'feedback'",params![task,member])
    };
    until("额度不足的成员独立进入等待", || {
        Ok(state(blocked)?["state"] == "waiting")
    })?;
    assert!(
        state(blocked)?["retry_at"]
            .as_i64()
            .is_some_and(|at| at > now())
    );
    fs::write(s.home.join("交付另一个回合"), "")?;
    until("同一任务的另一个成员交付", || {
        let other = state(other)?;
        ensure!(
            matches!(
                field(&other, "state"),
                "accepted" | "answered" | "delivered"
            ),
            "额度不足连带中断了其他成员，{}",
            other
        );
        Ok(other["state"] == "delivered")
    })?;
    let count = |sql: &str| -> Result<i64> { Ok(db.query_row(sql, [&task], |r| r.get(0))?) };
    if other == "co-1" {
        assert_eq!(
            count(
                "SELECT count(*) FROM jobs WHERE task_id=? AND kind='human' AND state='done' AND result='独立核对完毕'"
            )?,
            1
        );
    } else {
        assert_eq!(
            count("SELECT count(*) FROM events WHERE task_id=? AND kind='review.returned'")?,
            1
        );
    }
    assert_eq!(
        count("SELECT count(*) FROM events WHERE task_id=? AND kind='task.waiting'")?,
        1
    );
    assert_eq!(
        s.rpc("view.read", json!({"scope":"monitor","kind":"versions"}))?["waits"],
        1
    );
    assert_eq!(s.calls("turn/interrupt")?.len(), 0);
    // 主动请求检查时，检查者的回执还会单独派给产出者。原来的两份工作都不能重派。
    assert_eq!(
        count(
            "SELECT count(*) FROM attempts a JOIN jobs j ON j.id=a.job_id WHERE a.task_id=? AND j.kind<>'feedback'"
        )?,
        2
    );
    assert_eq!(
        s.wait(&task, "waiting")?["resume_at"],
        state(blocked)?["retry_at"]
    );
    s.control("stop", &task, 1)?;
    s.wait(&task, "stopped")?;
    s.stop()
}
#[test]
fn exhausted_reviewer_does_not_cancel_live_producer() -> Result<()> {
    quota_siblings("ch-1", "co-1")
}
#[test]
fn exhausted_producer_does_not_cancel_live_reviewer() -> Result<()> {
    quota_siblings("co-1", "ch-1")
}

#[test]
fn committed_answer_before_publication_is_delivered_once_after_restart() -> Result<()> {
    let mut s = Service::start()?;
    let p = json!({"request_id":id("Q"),"goal_id":"","text":"已发出后失联","media":[]});
    let received = s.rpc("message.send", p.clone())?;
    let task = required(&received, "task_id")?;
    s.wait_for_receipts(task, 1)?;
    s.crash()?;
    {
        // 复现两个事务之间的崩溃点。后台完全退出后按真实领取号走回执事务，故意不调用交付事务。
        let _owner = ipc::Owner::acquire(&s.root)?;
        let store = e0d::db::Store::create(&s.root)?;
        store.write(|db| {
            let a = one(
                db,
                "SELECT id,job_id FROM attempts WHERE task_id=? AND state='accepted'",
                [task],
            )?;
            let job = required(&a, "job_id")?;
            let attempt = required(&a, "id")?;
            assert!(e0d::queue::returned(
                db,
                job,
                attempt,
                "完成后尚未发布的核对结果"
            )?);
            assert!(!e0d::queue::returned(db, job, attempt, "重复到达的结果")?);
            Ok(())
        })?;
        let before=store.read(|db|one(db,"SELECT state,(SELECT count(*) FROM messages WHERE role='core') replies FROM attempts WHERE task_id=?",[task]))?;
        assert_eq!(before, json!({"state":"answered","replies":0}));
    }
    for i in 0..2 {
        s.launch()?;
        assert_eq!(s.rpc("message.send", p.clone())?, received);
        s.wait(task, "done")?;
        let db = s.db()?;
        let rows = query(
            &db,
            "SELECT m.text,m.reply_to,o.receiver FROM messages m JOIN outbox o ON o.message_id=m.id
            WHERE m.role='core' AND m.task_id=?",
            [task],
        )?;
        assert_eq!(
            json!(rows),
            json!([{"text":"完成后尚未发布的核对结果","reply_to":received["message_id"],"receiver":"human"}])
        );
        assert_eq!(
            one(
                &db,
                "SELECT count(*) n FROM attempts WHERE task_id=? AND state='delivered'",
                [task]
            )?["n"],
            1
        );
        assert_eq!(
            one(
                &db,
                "SELECT count(*) n FROM events WHERE task_id=? AND kind='task.completed'",
                [task]
            )?["n"],
            1
        );
        assert_eq!(s.calls("turn/start")?.len(), 1);
        drop(db);
        if i == 0 {
            s.crash()?;
        } else {
            s.stop()?;
        }
    }
    Ok(())
}

fn pause_researcher(s: &Service) -> Result<String> {
    let task = s.send("", "交研究者处理")?;
    s.wait_for_receipts(&task, 1)?;
    s.wait(&s.send("", "暂停研究者")?, "done")?;
    until("原生回合收到中断", || {
        Ok(s.calls("turn/interrupt")?.len() == 2)
    })?;
    Ok(task)
}

#[test]
fn pause_member_mid_turn_keeps_task() -> Result<()> {
    let mut s = Service::start()?;
    let task = pause_researcher(&s)?;
    let db = s.db()?;
    let paused = s.wait(&task, "waiting")?;
    assert!(field(&paused, "progress").contains("成员已暂停"));
    assert_eq!(
        one(
            &db,
            "SELECT state FROM jobs WHERE task_id=? AND member_id='re-1'",
            [&task]
        )?["state"],
        "queued"
    );
    assert!(!db.prepare("SELECT 1 FROM events WHERE task_id=? AND kind IN ('task.failed','task.stopped','task.waiting','job.failed')")?.exists([&task])?);
    assert_eq!(
        s.rpc("view.read", json!({"scope":"monitor","kind":"versions"}))?["waits"],
        0
    );
    let receipt = one(
        &db,
        "SELECT id FROM events WHERE task_id=? AND member_id='re-1' AND kind='receipt'",
        [&task],
    )?;
    s.stop()?;
    s.launch()?;
    assert_eq!(s.rpc("status", json!({}))?["queued"], 1);
    assert_eq!(s.rpc("study.progress", json!({}))?["ready"], 0);
    s.wait(&s.send("", "恢复研究者")?, "done")?;
    until("恢复后交付", || {
        Ok(one(&db, "SELECT state FROM tasks WHERE id=?", [&task])?["state"] == "done")
    })?;
    s.wait(&task, "done")?;
    let attempts = query(
        &db,
        "SELECT id,prior,state FROM attempts WHERE task_id=? AND member_id='re-1' ORDER BY rowid",
        [&task],
    )?;
    assert_eq!(attempts.len(), 2);
    assert_eq!(attempts[0]["state"], "waiting");
    assert_eq!(attempts[1]["prior"], attempts[0]["id"]);
    assert_eq!(attempts[1]["state"], "delivered");
    assert_eq!(
        one(
            &db,
            "SELECT count(*) n FROM handoffs WHERE task_id=? AND sender='re-1' AND recipient='co-1' AND kind='result'",
            [&task]
        )?["n"],
        1
    );
    assert_eq!(
        s.calls("turn/start")?
            .iter()
            .filter(|p| field(&p["input"][0], "text").contains(field(&receipt, "id")))
            .count(),
        1
    );
    s.stop()
}

#[test]
fn pause_with_unconfirmed_effect_never_replays_it() -> Result<()> {
    let mut s = Service::start()?;
    fs::write(s.home.join("工具未返回"), "")?;
    let task = pause_researcher(&s)?;
    s.wait(&task, "waiting")?;
    let before = s.calls("turn/start")?.len();
    s.wait(&s.send("", "恢复研究者")?, "done")?;
    let db = s.db()?;
    until("恢复领取时判定工具结果未知", || {
        Ok(one(&db, "SELECT state FROM tasks WHERE id=?", [&task])?["state"] == "unknown")
    })?;
    s.wait(&task, "unknown")?;
    let history = s.rpc(
        "view.read",
        json!({"scope":"monitor","kind":"events","task_id":task,"event_kind":"task.unknown"}),
    )?;
    assert_eq!(history["events"][0]["title"], "任务结果未知");
    assert_eq!(s.calls("turn/start")?.len(), before + 1, "只发送恢复指令");
    assert_eq!(
        one(
            &db,
            "SELECT count(*) n FROM attempts WHERE task_id=? AND member_id='re-1'",
            [&task]
        )?["n"],
        2
    );
    assert_eq!(fs::read_to_string(s.home.join("次数.txt"))?, "执行\n");
    s.stop()
}

#[test]
fn resume_before_interrupt_receipt_preserves_the_pause_reason() -> Result<()> {
    let mut s = Service::start()?;
    fs::write(s.home.join("延迟中断回执"), "")?;
    let task = pause_researcher(&s)?;
    s.wait(&s.send("", "恢复研究者")?, "done")?;
    fs::write(s.home.join("允许中断回执"), "")?;
    s.wait(&task, "done")?;
    assert_eq!(
        one(
            &s.db()?,
            "SELECT count(*) n FROM attempts WHERE task_id=? AND prior<>''",
            [&task]
        )?["n"],
        1
    );
    s.stop()
}

#[test]
fn failed_job_waits_for_the_last_delivery_before_failing_the_task() -> Result<()> {
    let mut s = Service::start()?;
    let task = s.send("", "检查者先失败")?;
    s.wait_for_receipts(&task, 2)?;
    let db = s.db()?;
    fs::write(s.home.join("确认检查失败"), "")?;
    until("检查工作失败", || {
        Ok(db
            .prepare("SELECT 1 FROM jobs WHERE task_id=? AND state='failed'")?
            .exists([&task])?)
    })?;
    assert_eq!(
        one(&db, "SELECT state FROM tasks WHERE id=?", [&task])?["state"],
        "running"
    );
    let events = || {
        query(
            &db,
            "SELECT kind FROM events WHERE task_id=? AND kind IN ('job.failed','task.failed','task.completed','turn.returned') ORDER BY seq",
            [&task],
        )
    };
    assert_eq!(events()?, [json!({"kind":"job.failed"})]);
    let failure_count = || {
        one(
            &db,
            "SELECT count(*) n FROM messages WHERE task_id=? AND kind='failure'",
            [&task],
        )
    };
    assert_eq!(failure_count()?["n"], 0);
    let history = s.rpc(
        "view.read",
        json!({"scope":"monitor","kind":"events","task_id":task,"event_kind":"job.failed"}),
    )?;
    assert_eq!(history["events"][0]["title"], "工作失败");
    fs::write(s.home.join("交付另一个回合"), "")?;
    let failed = s.wait(&task, "failed")?;
    assert!(field(&failed, "progress").contains("检查工作未通过"));
    assert_eq!(failure_count()?["n"], 1);
    assert_eq!(
        events()?,
        [
            json!({"kind":"job.failed"}),
            json!({"kind":"turn.returned"}),
            json!({"kind":"task.failed"})
        ]
    );
    s.stop()
}

#[test]
fn disabling_member_during_a_turn_declines_its_last_tool_and_erases_the_session() -> Result<()> {
    let mut s = Service::start()?;
    let task = s.send("", "交研究者处理")?;
    s.wait_for_receipts(&task, 1)?;
    let db = s.db()?;
    let a = one(
        &db,
        "SELECT turn_id,session_id FROM attempts WHERE task_id=? AND member_id='re-1' AND state='accepted'",
        [&task],
    )?;
    let home = s.root.join("native/codex/core/re-1");
    assert!(
        home.join(format!("{}.json", required(&a, "session_id")?))
            .is_file()
    );
    let update = s.send("", "中途停用研究者")?;
    s.wait(&update, "done")?;
    until("停用成员退出并清理", || {
        Ok(!home.exists()
            && one(
                &db,
                "SELECT count(*) n FROM events WHERE kind='member.cleaned' AND member_id='re-1'",
                [],
            )?["n"]
                == 1)
    })?;
    assert_eq!(s.calls("turn/interrupt")?[1]["turnId"], a["turn_id"]);
    assert_eq!(s.wait(&task, "failed")?["progress"], "成员已停用");
    assert_eq!(
        one(
            &db,
            "SELECT state,result FROM jobs WHERE task_id=? AND member_id='re-1'",
            [&task]
        )?,
        json!({"state":"failed","result":"成员已停用"})
    );
    assert_eq!(
        query(
            &db,
            "SELECT kind FROM events WHERE task_id=? AND kind IN ('job.failed','task.failed','task.stopped') ORDER BY seq",
            [&task]
        )?,
        [json!({"kind":"job.failed"}), json!({"kind":"task.failed"})]
    );
    let refusals = s.calls("late-dispatch")?;
    assert_eq!(refusals.len(), 1);
    assert_eq!(refusals[0]["success"], false);
    assert_eq!(
        one(
            &db,
            "SELECT count(*) n FROM members WHERE id IN ('re-1','ch-2') AND status='disabled'",
            []
        )?["n"],
        2
    );
    assert_eq!(
        one(
            &db,
            "SELECT count(*) n FROM sessions WHERE member_id='re-1'",
            []
        )?["n"],
        0
    );
    assert_eq!(
        one(
            &db,
            "SELECT count(*) n FROM tasks WHERE parent_id=?",
            [&task]
        )?["n"],
        0
    );
    assert_eq!(
        one(
            &db,
            "SELECT count(*) n FROM events WHERE task_id=? AND member_id='re-1' AND kind='receipt'",
            [&task]
        )?["n"],
        1
    );
    s.stop()
}

#[test]
fn watch_goal_change_restarts_only_a_readonly_review() -> Result<()> {
    let mut s = Service::start()?;
    let goal = s.goal()?;
    let plan = s.home.join("plan.md");
    let shared = s.home.join("shared");
    fs::create_dir(&shared)?;
    let update = |rev, open: bool| -> Result<Value> {
        s.signed_grant(json!({"request_id":id("G"),"action":"grant","id":goal,
        "rev":rev,"grant":{"roots":if open{vec![shared.clone()]}else{vec![]}}}))
    };
    update(1, true)?;
    let source = s.send(&goal, "关注方案：复查同一条委托")?;
    s.wait(&source, "done")?;
    let db = s.db()?;
    let card = one(&db, "SELECT id FROM decisions WHERE task_id=?", [source])?;
    s.signed_grant(
        json!({"action":"approve","request_id":id("C"),"id":required(&card,"id")?,"rev":1}),
    )?;
    watched(&s, "初始版本")?;

    let old = waiting_watch(&s, "等待撤销")?;
    let reference = s.rpc(
        "message.send",
        json!({"request_id":id("Q"),"task_id":old,
        "goal_id":goal,"text":"说明本次关注范围"}),
    )?;
    assert_ne!(reference["task_id"], old);
    let human = s.wait(required(&reference, "task_id")?, "done")?;
    assert_eq!(human["origin"], "human");
    assert_eq!(watch(&s)?["pending"], old);
    s.control("pause", &goal, 2)?;
    s.rpc(
        "work.control",
        json!({"request_id":id("G"),"action":"goal","id":goal,"rev":3,"text":"核对修改后的范围"}),
    )?;
    s.wait(&old, "stopped")?;
    let f = watch(&s)?;
    assert_eq!(f["baseline"], "初始版本");
    assert_eq!(f["pending"], "");
    assert_eq!(f["state"], "active");
    fs::write(&plan, "目标变化后的材料")?;
    s.control("resume", &goal, 4)?;
    watched(&s, "目标变化后的材料")?;

    let replies = query(
        &db,
        "SELECT m.text FROM messages m JOIN tasks t ON t.id=m.task_id WHERE t.origin='watch' ORDER BY m.seq",
        [],
    )?;
    assert_eq!(
        json!(replies),
        json!([{"text":"复核 初始版本"},{"text":"复核 目标变化后的材料"}])
    );
    let attempts = query(
        &db,
        "SELECT j.kind,a.ephemeral FROM attempts a JOIN jobs j ON a.job_id=j.id
        JOIN tasks t ON t.id=j.task_id WHERE t.origin='watch'",
        [],
    )?;
    assert_eq!(attempts.len(), 3);
    assert!(
        attempts
            .iter()
            .all(|a| a["kind"] == "watch" && a["ephemeral"] == 1)
    );
    let threads = s.calls("thread/start")?;
    for req in s
        .calls("turn/start")?
        .iter()
        .filter(|v| field(&v["input"][0], "text").contains("E0_SILENT"))
    {
        let profile = &req["fixtureSandbox"]["hash"];
        let begin = threads
            .iter()
            .find(|v| &v["fixtureSandbox"]["hash"] == profile)
            .context("缺少临时会话")?;
        let scope = &begin["fixtureSandbox"];
        assert_eq!(begin["ephemeral"], true);
        assert_eq!(
            scope["filesystem"][s.root.join("work/core").to_str().unwrap()],
            "read"
        );
        assert!(
            begin["dynamicTools"]
                .as_array()
                .unwrap()
                .iter()
                .all(|op| matches!(field(op, "name"), "e0_record_read" | "e0_record_search"))
        );
        let text = field(&req["input"][0], "text");
        if text.contains("收窄范围后的材料") {
            assert_eq!(scope["network"]["enabled"], true);
            assert!(text.contains("\"上次核对\":\"目标变化后的材料\""));
            assert!(text.contains("核对修改后的范围"));
        }
    }
    let pending = waiting_watch(&s, "等待撤销")?;
    let f = watch(&s)?;
    s.control(
        "follow.revoke",
        required(&f, "id")?,
        f["rev"].as_i64().unwrap(),
    )?;
    s.wait(&pending, "stopped")?;
    s.rpc(
        "work.control",
        json!({"request_id":id("G"),"action":"goal","id":goal,"rev":5,"text":"再次校准目标"}),
    )?;
    assert_eq!(watch(&s)?["state"], "revoked");
    assert_eq!(s.calls("turn/interrupt")?.len(), 2);
    s.stop()
}

#[test]
fn goal_preferences_and_progress_keep_their_scope() -> Result<()> {
    let mut s = Service::start()?;
    let a = s.goal()?;
    let b = s.goal()?;
    let run = |goal: &str, text: &str| -> Result<String> {
        let task = s.send(goal, text)?;
        s.wait(&task, "done")?;
        let db = s.db()?;
        Ok(db.query_row(
            "SELECT text FROM messages WHERE task_id=? AND kind='answer'",
            [task],
            |r| r.get(0),
        )?)
    };
    run(&a, "记住：只列结论")?;
    run(&b, "记住：只列结论")?;
    run(&b, "记住：只列结论")?;
    run(&a, "1小时后提醒我甲组核对")?;
    run(&b, "1小时后提醒我乙组核对")?;
    let db = s.db()?;
    let rows = query(
        &db,
        "SELECT goal_id,text FROM follows WHERE kind='preference' ORDER BY rowid",
        [],
    )?;
    assert_eq!(
        json!(rows),
        json!([{"goal_id":a,"text":"只列结论"},{"goal_id":b,"text":"只列结论"}])
    );
    let report = run(&a, "进度")?;
    assert!(report.contains("甲组核对") && !report.contains("乙组核对"));
    let all = run("", "进展")?;
    assert!(all.contains("甲组核对") && all.contains("乙组核对"));
    s.stop()
}

#[test]
fn follow_rejects_private_aliases_and_accepts_an_ordinary_file() -> Result<()> {
    let mut s = Service::start()?;
    let plan = s.home.join("plan.md");
    for name in [
        "codex/auth.json",
        "codex-sqlite/state.sqlite",
        ".claude.json",
        ".aws/credentials",
        ".netrc",
        ".git-credentials",
        ".npmrc",
        ".config/gh/hosts.yml",
    ] {
        let target = s.home.join(name);
        fs::create_dir_all(target.parent().unwrap())?;
        fs::write(&target, "用于权限测试的普通文本")?;
        fs::remove_file(&plan)?;
        std::os::unix::fs::symlink(&target, &plan)?;
        let task = s.send("", "关注方案：核实范围")?;
        let failed = s
            .wait(&task, "failed")
            .with_context(|| format!("关注 {name}"))?;
        assert!(
            field(&failed, "progress").contains("不能关注此私有文件"),
            "{name}"
        );
    }
    let db = s.db()?;
    assert!(!db.prepare("SELECT 1 FROM decisions")?.exists([])?);
    assert!(!db.prepare("SELECT 1 FROM follows")?.exists([])?);
    assert!(s.calls("turn/start")?.is_empty());
    fs::remove_file(&plan)?;
    fs::write(&plan, "初始版本")?;
    start_watch(&s)?;
    s.stop()
}

#[test]
fn completed_watch_cannot_be_reopened_as_writable_work() -> Result<()> {
    let mut s = Service::start()?;
    start_watch(&s)?;
    s.stop()?;
    let db = e0d::db::open(&s.root)?;
    let task = one(
        &db,
        "SELECT id FROM tasks WHERE origin='watch' AND state='done'",
        [],
    )?;
    let error = e0d::control::reopen(&db, field(&task, "id"), "co-1", "再核对").unwrap_err();
    assert!(error.to_string().contains("关注"));
    assert!(
        !db.prepare("SELECT 1 FROM jobs WHERE kind='repair'")?
            .exists([])?
    );
    Ok(())
}

#[test]
fn queued_watch_does_not_send_a_replaced_snapshot() -> Result<()> {
    let mut s = Service::start()?;
    start_watch(&s)?;
    let long = s.send("", "独立长任务")?;
    s.wait_for_receipts(&long, 1)?;
    let plan = s.home.join("plan.md");
    fs::write(&plan, "排队期间将被替换的内容")?;
    until("关注已排队", || {
        Ok(watch(&s)?["observed"] == "排队期间将被替换的内容")
    })?;
    let old = required(&watch(&s)?, "pending")?.to_owned();
    fs::write(&plan, "最新输入")?;
    s.control("stop", &long, 1)?;
    s.wait(&old, "stopped")?;
    watched(&s, "最新输入")?;
    assert!(
        s.calls("turn/start")?
            .iter()
            .all(|v| !v.to_string().contains("排队期间将被替换的内容"))
    );
    let other = s.home.join("codex/private-test");
    fs::hard_link(&plan, &other)?;
    until("关注对象不再唯一", || {
        Ok(watch(&s)?["state"] == "failed")
    })?;
    assert_eq!(watch(&s)?["baseline"], "最新输入");
    s.stop()
}

#[test]
fn codex_other_retries_once_on_the_same_thread_unless_a_tool_is_pending() -> Result<()> {
    let original = "failed to load workspace requirements: invalid input parameter";
    for (text, state, turns) in [
        ("首次回合出错", "done", 2),
        ("连续回合出错", "failed", 2),
        ("工具发出后出错", "unknown", 1),
        ("续跑时工具发出后出错", "unknown", 2),
    ] {
        let mut s = Service::start()?;
        let task = s.send("", text)?;
        let result = s.wait(&task, state)?;
        let calls = s.calls("turn/start")?;
        assert_eq!(calls.len(), turns);
        assert_eq!(s.calls("thread/start")?.len(), 1);
        assert_eq!(s.calls("thread/resume")?.len(), turns - 1);
        assert!(calls.iter().all(|c| c["threadId"] == calls[0]["threadId"]));
        let db = s.db()?;
        let errors = query(
            &db,
            "SELECT json_extract(data,'$.message') message FROM events WHERE task_id=?
             AND kind='failed' AND json_extract(data,'$.code')='other'",
            [&task],
        )?;
        assert_eq!(errors.len(), turns - usize::from(state == "done"));
        assert!(errors.iter().all(|e| e["message"] == original));
        let failures = query(
            &db,
            "SELECT text FROM messages WHERE task_id=? AND kind='failure'",
            [&task],
        )?;
        assert_eq!(failures.len(), usize::from(state != "done"));
        match state {
            "done" => {
                assert!(field(&calls[1]["input"][0], "text").contains("从已确认的进度接续"));
                assert_eq!(
                    one(
                        &db,
                        "SELECT text FROM messages WHERE task_id=? AND kind='answer'",
                        [&task]
                    )?["text"],
                    "已完成核对"
                );
            }
            "failed" => {
                assert_eq!(
                    failures[0]["text"],
                    format!("Codex 回合出错，已自动续跑一次仍失败。{original}")
                );
                assert_eq!(
                    one(&db, "SELECT state FROM jobs WHERE task_id=?", [&task])?["state"],
                    "failed"
                );
            }
            _ => {
                assert!(field(&result, "progress").contains("结果未知"));
                assert_eq!(fs::read_to_string(s.home.join("次数.txt"))?, "执行\n");
            }
        }
        s.stop()?;
    }
    Ok(())
}

#[test]
fn quota_with_unconfirmed_action_is_not_replayed_after_restart() -> Result<()> {
    for text in [
        "等待工具时限额",
        "后台命令未结束时限额",
        "命令结果缺失时限额",
    ] {
        let mut s = Service::start()?;
        let task = s.send("", text)?;
        let blocked = s.wait(&task, "unknown")?;
        assert!(field(&blocked, "progress").contains("结果未知"));
        s.stop()?;
        s.launch()?;
        s.wait(&task, "unknown")?;
        assert_eq!(s.calls("turn/start")?.len(), 1);
        assert_eq!(fs::read_to_string(s.home.join("次数.txt"))?, "执行\n");
        assert_eq!(
            one(
                &s.db()?,
                "SELECT count(*) n FROM jobs WHERE task_id=? AND state='queued'",
                [&task]
            )?["n"],
            0
        );
        s.stop()?;
    }
    Ok(())
}

#[test]
fn quota_after_confirmed_work_continues_from_receipts_without_reissuing_input() -> Result<()> {
    for (text, event_kind) in [
        ("执行后限额", "receipt"),
        ("新建子任务后限额", "member.operation"),
    ] {
        let mut s = Service::start()?;
        let task = s.send("", text)?;
        let blocked = s.wait(&task, "waiting")?;
        assert!(blocked["resume_at"].as_i64().is_some_and(|at| at > now()));
        s.stop()?;
        // 只在持有独占锁的隔离服务里模拟额度已经恢复，保留所有原始回执。
        let receipt = {
            let _owner = ipc::Owner::acquire(&s.root)?;
            let store = e0d::db::Store::create(&s.root)?;
            store.write(|db| {
                let receipt = one(
                    db,
                    "SELECT id FROM events WHERE task_id=? AND kind=? ORDER BY seq DESC LIMIT 1",
                    params![task, event_kind],
                )?;
                assert_eq!(
                    db.execute(
                        "UPDATE jobs SET retry_at=0 WHERE task_id=? AND state='queued'",
                        [&task]
                    )?,
                    1
                );
                Ok(required(&receipt, "id")?.to_owned())
            })?
        };
        s.launch()?;
        let db = s.db()?;
        until("额度恢复并重新领取同一工作", || {
            Ok(one(
                &db,
                "SELECT count(*) n FROM attempts WHERE task_id=?",
                [&task],
            )?["n"]
                == 2)
        })?;
        s.wait(&task, "done")?;
        let calls = s.calls("turn/start")?;
        let prompts = calls
            .iter()
            .map(|c| field(&c["input"][0], "text"))
            .collect::<Vec<_>>();
        assert_eq!(
            prompts
                .iter()
                .filter(|p| p.ends_with(&format!("\n本次输入\n{text}")))
                .count(),
            1
        );
        assert!(
            prompts
                .iter()
                .any(|p| p.contains(&receipt) && p.contains("不重复"))
        );
        if event_kind == "receipt" {
            assert_eq!(fs::read_to_string(s.home.join("次数.txt"))?, "执行\n");
        } else {
            assert_eq!(
                one(
                    &s.db()?,
                    "SELECT count(*) n FROM tasks WHERE parent_id=?",
                    [&task]
                )?["n"],
                1
            );
        }
        s.stop()?;
    }
    Ok(())
}

#[test]
fn paused_member_reply_survives_recovery_and_resumes_once() -> Result<()> {
    let mut s = Service::start()?;
    let task = s.send("", "交研究者处理")?;
    s.wait_for_receipts(&task, 1)?;
    s.crash()?;
    {
        let _owner = ipc::Owner::acquire(&s.root)?;
        let store = e0d::db::Store::create(&s.root)?;
        let claim=store.read(|db|one(db,"SELECT a.id attempt_id,a.job_id,w.item_id work_item FROM attempts a
            JOIN work_turns w ON w.job_id=a.job_id WHERE a.member_id='re-1' AND a.task_id=? AND a.state='accepted'",[&task]))?;
        assert!(e0d::queue::return_native(&store, &claim, "研究者已经核验")?);
        store.write(|db| {
            db.execute("UPDATE members SET status='paused' WHERE id='re-1'", [])?;
            Ok(())
        })?;
    }
    for _ in 0..2 {
        s.launch()?;
        s.wait(&task, "waiting")?;
        assert_eq!(
            one(
                &s.db()?,
                "SELECT count(*) n FROM messages WHERE task_id=? AND member_id='re-1'",
                [&task]
            )?["n"],
            0
        );
        s.stop()?;
    }
    s.launch()?;
    let resume = s.send("", "恢复研究者")?;
    s.wait(&resume, "done")?;
    let db = s.db()?;
    until("仅发布已经取得的成员答复", || {
        Ok(one(&db, "SELECT state FROM tasks WHERE id=?", [&task])?["state"] == "done")
    })?;
    s.stop()?;
    s.launch()?;
    s.wait(&task, "done")?;
    assert_eq!(
        one(
            &db,
            "SELECT count(*) n FROM handoffs WHERE task_id=? AND sender='re-1' AND recipient='co-1' AND kind='result' AND text='研究者已经核验'",
            [&task]
        )?["n"],
        1
    );
    assert_eq!(
        one(
            &db,
            "SELECT count(*) n FROM messages WHERE task_id=? AND member_id='co-1' AND kind='answer'",
            [&task]
        )?["n"],
        1
    );
    assert_eq!(
        one(
            &db,
            "SELECT count(*) n FROM attempts WHERE task_id=? AND member_id='re-1'",
            [&task]
        )?["n"],
        1
    );
    s.stop()
}

#[test]
fn quota_exhaustion_waits_for_the_reported_reset() -> Result<()> {
    // 能否超出订阅额度由账号后台决定。账号拒绝时，回合按实际短窗的重置时间等待。
    let mut s = Service::start()?;
    let goal = s.goal()?;
    let check = |task: &str| -> Result<i64> {
        let t = s.wait(task, "waiting")?;
        let data = one(
            &s.db()?,
            "SELECT json_extract(data,'$.limits.primary.resetsAt') AS reset FROM events WHERE task_id=? AND kind='limits' ORDER BY seq DESC LIMIT 1",
            [task],
        )?;
        let reset = data["reset"]
            .as_i64()
            .context("缺少实际短窗额度的重置时间")?
            * 1000;
        assert!(reset > now() + 3_500_000);
        assert_eq!(t["resume_at"], reset);
        Ok(reset)
    };
    let before = s.calls("turn/start")?.len();
    let first = s.send(&goal, "核对用量恢复时间")?;
    let goal_reset = check(&first)?;
    let next = s.send("", "核对用量恢复时间")?;
    let core_reset = check(&next)?;
    assert_eq!(s.wait(&first, "waiting")?["resume_at"], goal_reset);
    assert_eq!(s.wait(&next, "waiting")?["resume_at"], core_reset);
    assert_eq!(s.calls("turn/start")?.len(), before + 2);
    s.stop()
}
