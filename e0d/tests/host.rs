#![cfg(debug_assertions)]
use anyhow::{Context, Result, bail, ensure};
use e0d::{db::*, ipc};
use rusqlite::{Connection, OpenFlags, params};
use serde_json::{Value, json};
use std::{
    fs,
    io::BufReader,
    os::unix::net::UnixStream,
    path::PathBuf,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

struct Host {
    dir: tempfile::TempDir,
    root: PathBuf,
    child: Option<Child>,
    live: bool,
    fixture: &'static str,
}
impl Host {
    fn new(live: bool) -> Result<Self> {
        Self::with_fixture(live, "team.cjs")
    }
    fn with_fixture(live: bool, fixture: &'static str) -> Result<Self> {
        let dir = tempfile::Builder::new()
            .prefix("e0-host-")
            .tempdir_in(option_env!("E0_REPLAY_TMP").unwrap_or("/tmp"))?;
        let root = dir.path().canonicalize()?.join("state");
        let mut host = Self {
            dir,
            root,
            child: None,
            live,
            fixture,
        };
        host.start()?;
        Ok(host)
    }
    fn start(&mut self) -> Result<()> {
        let mut command = Command::new(env!("CARGO_BIN_EXE_e0d"));
        command
            .arg("serve")
            .arg("--data")
            .arg(&self.root)
            .stdin(Stdio::null());
        if !self.live {
            let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
            if self.dir.path().join("trace").is_dir() {
                command.env("E0_FIXTURE_TRACE", self.dir.path().join("trace"));
            }
            command
                .env("HOME", self.dir.path())
                .env("CODEX_HOME", self.dir.path().join("codex"))
                .env("E0_CODEX_BIN", fixtures.join("codex.cjs"))
                .env("E0_CLAUDE_BRIDGE", fixtures.join("claude.cjs"))
                .env("E0_CLAUDE_LOG", self.dir.path().join("claude.jsonl"))
                .env(
                    "E0_CLAUDE_USER",
                    fs::read_to_string(self.dir.path().join("account"))
                        .unwrap_or_else(|_| "身份一".into()),
                )
                .env("ANTHROPIC_API_KEY", "测试不应继承")
                .env("E0_FIXTURE_MODULE", fixtures.join(self.fixture))
                .env("E0_FIXTURE_LOG", self.dir.path().join("requests.jsonl"));
        } else {
            command
                .env_remove("E0_CODEX_BIN")
                .env_remove("E0_CLAUDE_BRIDGE");
        }
        self.child = Some(command.spawn()?);
        let until = Instant::now() + Duration::from_secs(15);
        while self.rpc("status", json!({})).is_err() {
            ensure!(
                Instant::now() < until && self.child.as_mut().unwrap().try_wait()?.is_none(),
                "后台未启动"
            );
            thread::sleep(Duration::from_millis(50));
        }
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
        socket.set_read_timeout(Some(Duration::from_secs(30)))?;
        let mut reader = BufReader::new(socket.try_clone()?);
        ipc::send(&mut socket, &json!({"method":"hello","params":info,"id":1}))?;
        ensure!(
            ipc::receive(&mut reader)?.unwrap()["result"] == info,
            "握手不符"
        );
        ipc::send(&mut socket, &json!({"method":method,"params":p,"id":2}))?;
        let result = ipc::receive(&mut reader)?.context("没有 UI 响应")?;
        if let Some(err) = result["error"].as_str() {
            bail!("{err}")
        }
        Ok(result["result"].clone())
    }
    fn send(&self, text: &str) -> Result<String> {
        let r = self.rpc(
            "message.send",
            json!({"request_id":id("q"),"media":[],"text":text,"goal_id":""}),
        )?;
        Ok(required(&r, "task_id")?.to_owned())
    }
    fn wait(&self, task: &str, state: &str) -> Result<Value> {
        let limit = Instant::now() + Duration::from_secs(if self.live { 360 } else { 18 });
        let db = self.db()?;
        loop {
            let t = one(&db, "SELECT * FROM tasks WHERE id=?", [task])?;
            if t["state"] == state && (state != "done" || t["cleaned"] == 1) {
                return Ok(t);
            }
            if Instant::now() > limit
                || (matches!(field(&t, "state"), "failed" | "unknown")
                    || t["state"] == "waiting"
                        && t["progress"] != "还在跟进"
                        && t["progress"] != "等待委派结果")
                    && t["state"] != state
            {
                bail!(
                    "等待{state}，实际 {}。{}。派发记录 {}",
                    t["state"],
                    t["progress"],
                    json!(query(
                        &db,
                        "SELECT kind,state,result FROM jobs WHERE task_id=?",
                        [task]
                    )?)
                )
            }
            thread::sleep(Duration::from_millis(60));
        }
    }
    fn done(&self, text: &str) -> Result<String> {
        let id = self.send(text)?;
        self.wait(&id, "done")?;
        Ok(id)
    }
    fn check_dispatch(&self, task: &str) -> Result<()> {
        let db = self.db()?;
        let jobs = query(
            &db,
            "SELECT kind,member_id,state,result FROM jobs WHERE task_id=? ORDER BY rowid",
            [task],
        )?;
        assert_eq!(
            jobs.iter().map(|j| field(j, "kind")).collect::<Vec<_>>(),
            ["human", "delegate", "work_result", "verify"]
        );
        assert_eq!(jobs[0]["result"], "");
        assert!(jobs.iter().all(|j| j["state"] == "done"));
        assert!(field(&jobs[2], "result") != "");
        let list = self.rpc("view.read", json!({"kind":"checklist","task_id":task}))?;
        for group in list["groups"].as_array().unwrap() {
            assert_eq!(group["done"], group["total"]);
        }
        let dirs = query(
            &db,
            "SELECT kind,resource FROM work_items WHERE list_id=? AND kind IN ('process','temporary')",
            [task],
        )?;
        assert_eq!(dirs.len(), jobs.len() * 2);
        for dir in dirs.iter().filter(|d| d["kind"] == "temporary") {
            assert!(!std::path::Path::new(field(dir, "resource")).exists());
        }
        assert!(!self.root.join("trees").join(field(&list, "space")).exists());
        Ok(())
    }
    fn wait_for_researcher_cleanup(&self) -> Result<()> {
        // 任务目录先清理。成员会话与笔记由同一轮调度的后续步骤释放。
        let deadline = Instant::now() + Duration::from_secs(18);
        let db = self.db()?;
        while !db.query_row(
            "SELECT EXISTS(SELECT 1 FROM events WHERE kind='member.cleaned' AND member_id='re-1')",
            [],
            |r| r.get::<_, bool>(0),
        )? {
            ensure!(Instant::now() < deadline, "停用后未收到成员清理回执");
            thread::sleep(Duration::from_millis(60));
        }
        Ok(())
    }
    fn stop(&mut self) -> Result<()> {
        self.rpc("shutdown", json!({}))?;
        let deadline = Instant::now() + Duration::from_secs(20);
        while self.child.as_mut().unwrap().try_wait()?.is_none() {
            ensure!(Instant::now() < deadline, "后台未停止");
            thread::sleep(Duration::from_millis(50));
        }
        self.child = None;
        Ok(())
    }
}
impl Drop for Host {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = self.rpc("shutdown", json!({}));
            for _ in 0..40 {
                if matches!(child.try_wait(), Ok(Some(_))) {
                    return;
                }
                thread::sleep(Duration::from_millis(50));
            }
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[test]
fn direct_goal_repairs_only_the_missing_understanding_once() -> Result<()> {
    let host = Host::with_fixture(false, "../../../desktop/tests/fixtures/workspace.cjs")?;
    let db = host.db()?;
    for (input, expected, attempts) in [
        ("核对清单原件", "done", 1),
        ("仅首轮漏交理解", "done", 2),
        ("首轮只填理解正文", "done", 2),
        ("始终仅发普通回复", "failed", 2),
        ("记住：按原话建立长期材料复核", "done", 1),
    ] {
        let receipt = host.rpc(
            "message.send",
            json!({"request_id":id("q"),"text":input,"new_goal":{"name":""}}),
        )?;
        let task = required(&receipt, "task_id")?;
        host.wait(task, expected)?;
        let counts = one(&db, "SELECT name,
            (SELECT count(*) FROM attempts WHERE task_id=?1) attempts,
            (SELECT count(*) FROM messages WHERE task_id=?1 AND kind='answer') answers,
            (SELECT count(*) FROM messages WHERE task_id=?1 AND kind='failure') failures,
            (SELECT count(*) FROM revisions WHERE goal_id=g.id AND kind='understanding' AND message_id=g.origin_id) records
            FROM goals g WHERE id=(SELECT goal_id FROM tasks WHERE id=?1)", [task])?;
        if expected == "done" {
            assert_eq!(
                counts,
                json!({"name":"材料复核","attempts":attempts,"answers":1,"failures":0,"records":1}),
                "{input}"
            );
            if attempts == 2 {
                let repair = one(
                    &db,
                    "SELECT a.ephemeral,j.grants FROM attempts a JOIN jobs j ON a.job_id=j.id WHERE j.task_id=? ORDER BY a.rowid DESC LIMIT 1",
                    [task],
                )?;
                assert_eq!(repair["ephemeral"], 1);
                assert_eq!(parsed(field(&repair, "grants"))["roots"], json!([]));
                let session = || {
                    one(
                        &db,
                        "SELECT session_id FROM sessions WHERE goal_id=?",
                        [field(&receipt, "goal_id")],
                    )
                };
                let previous = session()?;
                let next = host.rpc(
                    "message.send",
                    json!({"request_id":id("q"),"goal_id":receipt["goal_id"],"text":"第二版"}),
                )?;
                host.wait(required(&next, "task_id")?, "done")?;
                assert_eq!(session()?, previous, "补交不可覆盖原对话");
            }
        } else {
            assert_eq!(
                counts,
                json!({"name":input,"attempts":attempts,"answers":0,"failures":1,"records":0}),
                "{input}"
            );
        }
    }
    Ok(())
}

#[test]
fn handoffs_compaction_restart_release() -> Result<()> {
    let mut host = Host::new(false)?;
    let db = host.db()?;
    let first = host.done("写入原文")?;
    let session = one(
        &db,
        "SELECT session_id,compact FROM sessions WHERE member_id='co-1'",
        [],
    )?;
    assert_eq!(session["compact"], 1);
    host.stop()?;
    drop(db);
    host.start()?;
    let db = host.db()?;
    host.done("核对同一会话")?;
    assert_eq!(
        one(
            &db,
            "SELECT session_id FROM sessions WHERE member_id='co-1'",
            []
        )?["session_id"],
        session["session_id"]
    );
    assert_eq!(
        one(
            &db,
            "SELECT count(*) n FROM events WHERE kind='compacted'",
            []
        )?["n"],
        1
    );
    let delegated = host.done("交接")?;
    let reply = one(
        &db,
        "SELECT member_id,text FROM messages WHERE role='core' AND task_id=?",
        [&delegated],
    )?;
    assert_eq!(reply["member_id"], "co-1");
    host.check_dispatch(&delegated)?;
    let requests = fs::read_to_string(host.dir.path().join("requests.jsonl"))?;
    assert_eq!(
        requests
            .lines()
            .filter(|s| parsed(s)["method"] == "turn/interrupt")
            .count(),
        1
    );
    assert_eq!(reply["text"], "研究者独立答复");
    assert_eq!(
        one(
            &db,
            "SELECT count(*) n FROM handoffs WHERE recipient='co-1' AND kind='result' AND task_id=?",
            [&delegated]
        )?["n"],
        1
    );
    let book = host.root.join("notes/core/re-1/general/codex.md");
    assert_eq!(fs::read_to_string(&book)?, "独立研究笔记");
    host.done("停用研究成员")?;
    host.wait_for_researcher_cleanup()?;
    assert!(!book.exists());
    assert_eq!(
        fs::read_to_string(host.root.join("notes/core/co-1/general/codex.md"))?,
        "协调者本人记录"
    );
    assert!(!host.root.join("native/codex/core/re-1").exists());
    assert_eq!(
        one(
            &db,
            "SELECT count(*) n FROM sessions WHERE member_id='re-1'",
            []
        )?["n"],
        0
    );
    assert!(
        one(
            &db,
            "SELECT count(*) n FROM events WHERE task_id=? AND kind='receipt'",
            [first]
        )?["n"]
            .as_i64()
            .unwrap()
            > 0
    );
    let file = host.done("真实文件操作")?;
    let a = one(&db, "SELECT id FROM artifacts WHERE task_id=?", [&file])?;
    let opened = host.rpc("artifact.open", a)?;
    assert_eq!(fs::read_to_string(field(&opened, "path"))?, "资料");
    assert!(!host.root.join("drafts").join(&file).exists());
    assert_eq!(
        one(
            &db,
            "SELECT count(*) n FROM jobs WHERE member_id='ch-1' AND task_id=?",
            [file]
        )?["n"],
        0
    );
    let v = host.done("复核")?;
    assert_eq!(
        one(&db, "SELECT count(*) n FROM jobs WHERE task_id=?", [v])?["n"],
        3
    );
    host.stop()
}

#[test]
fn independent_chat_and_timed_delivery_without_window() -> Result<()> {
    let mut host = Host::new(false)?;
    let t = host.send("挂起长任务")?;
    host.wait(&t, "running")?;
    host.done("进展")?;
    host.done("另一个问题")?;
    let db = host.db()?;
    assert!(
        one(&db, "SELECT count(*) n FROM attempts WHERE ephemeral=1", [])?["n"]
            .as_i64()
            .unwrap()
            > 0
    );
    host.done("1 秒后提醒我核对恢复")?;
    thread::sleep(Duration::from_millis(1800));
    assert_eq!(
        one(
            &db,
            "SELECT count(*) n FROM messages WHERE kind='reminder'",
            []
        )?["n"],
        1
    );
    host.rpc(
        "work.control",
        json!({"request_id":id("Q"),"id":t,"rev":1,"action":"stop"}),
    )?;
    host.wait(&t, "stopped")?;
    let started = Instant::now();
    while !fs::read_to_string(host.dir.path().join("requests.jsonl"))?.contains("turn/interrupt") {
        ensure!(started.elapsed() < Duration::from_secs(4), "未发出定向中断");
        thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(
        one(
            &db,
            "SELECT count(*) n FROM messages WHERE task_id=? AND role='core'",
            [t]
        )?["n"],
        0
    );
    let lost = host.send("制造原生断线")?;
    host.wait(&lost, "unknown")?;
    let goal = host.done("长期工作")?;
    let row = one(
        &db,
        "SELECT id FROM goals WHERE origin_id=(SELECT source FROM tasks WHERE id=?)",
        [&goal],
    )?;
    host.rpc(
        "work.control",
        json!({"request_id":id("R"),"action":"pause","id":row["id"],"rev":1}),
    )?;
    assert_eq!(
        one(
            &db,
            "SELECT state FROM goals WHERE id=? ",
            params![field(&row, "id")]
        )?["state"],
        "paused"
    );
    host.stop()
}

#[test]
#[ignore = "真实 Codex 低档两轮和一次原生压缩，仅限本机验收"]
fn live_restart_compact_and_read() -> Result<()> {
    let mut host = Host::new(true)?;
    let stamp = id("原话");
    let needle = format!(
        "给下一轮的决定是先取原文再核对，校验词为{stamp}。本轮只回复「已记录」，不调用工具。"
    );
    let first = host.done(&needle)?;
    let db = host.db()?;
    let before = one(&db, "SELECT source FROM tasks WHERE id=?", [&first])?;
    let session = one(
        &db,
        "SELECT session_id FROM sessions WHERE member_id='co-1'",
        [],
    )?;
    let sid = field(&session, "session_id");
    println!(
        "第一回合完成。{}",
        json!(query(
            &db,
            "SELECT json_extract(data,'$.usage.delta.totalTokens') token FROM events WHERE kind='usage'",
            []
        )?)
    );
    host.stop()?;
    drop(db);
    // 仅在完全停止的隔离数据集内，触发已由协议替身验证过的自动压缩条件。
    {
        let _lock = ipc::Owner::acquire(&host.root)?;
        let db = open(&host.root)?;
        assert_eq!(
            db.execute("UPDATE sessions SET compact=1 WHERE member_id='co-1'", [])?,
            1
        );
    }
    host.start()?;
    let message = field(&before, "source");
    let question = format!(
        "请先凭你的记忆说出上轮校验词，再调用 e0_record_read 工具一次，kind 为 message，id 为 {message}。回答上轮的决定原话和校验词即可，不要做其他操作。"
    );
    let second = host.done(&question)?;
    let db = host.db()?;
    let after = one(
        &db,
        "SELECT session_id FROM sessions WHERE member_id='co-1'",
        [],
    )?;
    let response = one(
        &db,
        "SELECT text FROM messages WHERE task_id=? AND role='core'",
        [&second],
    )?;
    let compact = one(
        &db,
        "SELECT count(*) n FROM events WHERE kind='compacted'",
        [],
    )?;
    let reads = one(
        &db,
        "SELECT count(*) n FROM events WHERE kind='record.read' AND read_of=?",
        [message],
    )?;
    let usage = query(
        &db,
        "SELECT json_extract(data,'$.usage.delta') delta,json_extract(data,'$.usage.total.totalTokens') cumulative FROM events WHERE kind='usage'",
        [],
    )?;
    let usage = json!(usage);
    let memory = field(&response, "text").contains(&stamp);
    let answer = field(&response, "text").contains("先取原文再核对");
    println!(
        "同一会话={}，压缩={}，原文读取={}，校验词={}，原决定={}，用量={usage}",
        after == session,
        compact["n"],
        reads["n"],
        memory,
        answer
    );
    host.stop()?;
    let home = host.root.join("native/codex/core/co-1");
    e0d::native::delete(&home, sid)?;
    fn files(dir: &std::path::Path, sid: &str) -> Result<usize> {
        let mut n = 0;
        for entry in fs::read_dir(dir)? {
            let f = entry?;
            if f.file_type()?.is_dir() {
                n += files(&f.path(), sid)?
            } else if f.file_name().to_string_lossy().contains(sid) {
                n += 1
            }
        }
        Ok(n)
    }
    let left = files(&home, sid)?;
    println!(
        "删除后同号会话文件 {left}，历史回执 {}",
        one(
            &db,
            "SELECT count(*) n FROM events WHERE kind='receipt'",
            []
        )?["n"]
    );
    assert_eq!(left, 0);
    assert_eq!(after, session);
    assert_eq!(compact["n"], 1);
    assert_eq!(reads["n"], 1);
    assert!(memory && answer);
    Ok(())
}

impl Host {
    fn select(&self, provider: &str, model: &str, effort: &str) -> Result<()> {
        let v = self.rpc("view.read", json!({}))?;
        self.rpc(
            "model.set",
            json!({"provider":provider,"model":model,"effort":effort,"rev":v["model"]["rev"]}),
        )?;
        Ok(())
    }
    fn claude_requests(&self) -> Result<Vec<Value>> {
        let text = fs::read_to_string(self.dir.path().join("claude.jsonl"))?;
        Ok(text
            .lines()
            .map(serde_json::from_str)
            .collect::<serde_json::Result<Vec<_>>>()?)
    }
}
#[test]
fn model_choices_keep_each_clients_latest_save_across_restart() -> Result<()> {
    let mut host = Host::new(false)?;
    assert_eq!(
        host.rpc("view.read", json!({}))?["model_choices"],
        json!({})
    );
    host.select("codex", "", "low")?;
    host.select("claude", "claude-unlisted", "default")?;
    host.select("codex", "test", "high")?;
    host.stop()?;
    host.start()?;
    let view = host.rpc("view.read", json!({}))?;
    assert_eq!(
        view["model_choices"],
        json!({
            "codex":{"provider":"codex","model":"test","effort":"high","rev":4},
            "claude":{"provider":"claude","model":"claude-unlisted","effort":"default","rev":4}
        })
    );
    assert_eq!(view["model"], view["model_choices"]["codex"]);
    host.stop()
}

#[test]
fn claude_uses_same_task_semantics_and_isolated_state() -> Result<()> {
    let mut host = Host::new(false)?;
    let since = Instant::now();
    let cat = loop {
        let options = host.rpc("models.list", json!({"provider":"claude"}))?;
        if options["checking"] != true {
            break options;
        }
        ensure!(since.elapsed() < Duration::from_secs(5), "首次核对尚未完成");
        thread::sleep(Duration::from_millis(20));
    };
    assert!(cat["account"].as_str().unwrap().starts_with("已登录"));
    assert_eq!(cat["models"][1]["efforts"].as_array().unwrap().len(), 3);
    assert!(!cat.to_string().contains("identity"));
    assert!(host.select("claude", "claude-fixture", "ultra").is_err());
    host.done("不可自动传给另一宿主")?;
    host.select("claude", "claude-fixture", "low")?;
    host.done("交付准备")?;
    let select_session = || {
        host.db().and_then(|db| {
            one(
                &db,
                "SELECT session_id FROM sessions WHERE provider='claude' AND member_id='co-1'",
                [],
            )
        })
    };
    let prior = select_session()?;
    host.stop()?;
    host.start()?;
    let delegated = host.done("协作委派")?;
    let db = host.db()?;
    assert_eq!(
        one(
            &db,
            "SELECT session_id FROM sessions WHERE provider='claude' AND member_id='co-1'",
            []
        )?,
        prior
    );
    let result = one(
        &db,
        "SELECT text,member_id FROM messages WHERE task_id=? AND kind='answer'",
        [&delegated],
    )?;
    assert_eq!(result, json!({"text":"研究者已复核","member_id":"co-1"}));
    host.check_dispatch(&delegated)?;
    let frames = host.claude_requests()?;
    let starts: Vec<_> = frames.iter().filter(|f| f["op"] == "run").collect();
    assert_eq!(starts.len(), 5);
    assert_eq!(frames.iter().filter(|f| f["op"] == "interrupt").count(), 1);
    assert!(starts[0]["session"].is_null());
    assert!(
        !starts[0]["prompt"]
            .as_str()
            .unwrap()
            .contains("不可自动传给另一宿主")
    );
    assert_eq!(starts[1]["session"], prior["session_id"]);
    assert!(starts[2]["session"].is_null());
    assert!(starts.iter().all(|s| s["network"] == true));
    assert_eq!(frames.iter().filter(|f| f["op"] == "dispatch").count(), 5);
    assert!(frames.iter().any(|f| f["op"] == "reply" && f["ok"] == true));
    let file = host.done("真实落盘")?;
    let asset = one(
        &db,
        "SELECT id,path FROM artifacts WHERE task_id=?",
        [&file],
    )?;
    assert_eq!(fs::read_to_string(field(&asset, "path"))?, "核对通过");
    let trace = one(
        &db,
        "SELECT e.flow_id,e.group_id,e.action_id,e.member_id,e.data,a.provider,a.effort FROM events e JOIN attempts a ON e.attempt_id=a.id WHERE e.task_id=? AND e.kind='receipt' AND e.action_id='command' AND json_extract(e.data,'$.stage')='completed'",
        [&file],
    )?;
    assert_eq!(trace["provider"], "claude");
    assert_eq!(trace["group_id"], "core");
    assert_eq!(trace["effort"], "low");
    assert_eq!(trace["member_id"], "en-1");
    assert_eq!(trace["action_id"], "command");
    assert_eq!(parsed(field(&trace, "data"))["host_tool"], "e0_command");
    assert_eq!(parsed(field(&trace, "data"))["item"]["exitCode"], 0);
    assert!(
        !host
            .claude_requests()?
            .iter()
            .any(|f| field(f, "home").ends_with("ch-1"))
    );
    host.done("主动检查")?;
    let frames = host.claude_requests()?;
    let reviewer = frames
        .iter()
        .find(|f| field(f, "home").ends_with("ch-1"))
        .unwrap();
    assert!(field(reviewer, "cwd").contains("/drafts/"));
    assert_eq!(reviewer["writable_roots"], json!([]));
    assert!(
        reviewer["readable_roots"][0]
            .as_str()
            .unwrap()
            .ends_with("work/core")
    );
    host.done("停用研究者")?;
    host.wait_for_researcher_cleanup()?;
    assert!(host.claude_requests()?.iter().any(|f| f["op"] == "delete"));
    assert!(!host.root.join("native/claude/core/re-1").exists());
    assert_eq!(
        one(
            &db,
            "SELECT count(*) n FROM sessions WHERE member_id='co-1'",
            []
        )?["n"],
        2
    );
    host.stop()
}
#[test]
fn claude_interrupt_and_identity_guard_before_dispatch() -> Result<()> {
    let mut host = Host::new(false)?;
    host.select("claude", "claude-fixture", "medium")?;
    let task = host.send("等待中断")?;
    let db = host.db()?;
    let start = Instant::now();
    while !one(&db, "SELECT turn_id FROM attempts WHERE task_id=?", [&task])
        .is_ok_and(|v| !field(&v, "turn_id").is_empty())
    {
        ensure!(start.elapsed() < Duration::from_secs(15), "未收到原生受理");
        thread::sleep(Duration::from_millis(60));
    }
    host.select("codex", "test", "low")?;
    host.done("独立问题")?;
    host.rpc(
        "work.control",
        json!({"request_id":id("C"),"id":task,"action":"stop","rev":1}),
    )?;
    host.stop()?;
    let frames = host.claude_requests()?;
    assert_eq!(frames.iter().filter(|f| f["op"] == "interrupt").count(), 1);
    assert_eq!(
        one(
            &db,
            "SELECT state,provider,effort FROM attempts WHERE task_id=?",
            [&task]
        )?,
        json!({"state":"interrupted","provider":"claude","effort":"medium"})
    );
    fs::write(host.dir.path().join("account"), "身份二")?;
    host.start()?;
    host.select("claude", "claude-fixture", "low")?;
    let changed = host.send("不能发给身份二")?;
    host.wait(&changed, "waiting")?;
    assert_eq!(
        host.claude_requests()?
            .iter()
            .filter(|f| f["op"] == "dispatch")
            .count(),
        1
    );
    assert_eq!(
        one(
            &db,
            "SELECT count(*) n FROM events WHERE task_id=? AND kind='failed' AND json_extract(data,'$.code')='account_changed'",
            [&changed]
        )?["n"],
        1
    );
    host.stop()
}

#[test]
fn claude_post_dispatch_disconnection_quota_and_secrets() -> Result<()> {
    let mut host = Host::new(false)?;
    host.select("claude", "claude-fixture", "high")?;
    let quota = host.send("额度不足")?;
    host.wait(&quota, "waiting")?;
    assert!(
        !host
            .claude_requests()?
            .iter()
            .any(|f| f["op"] == "dispatch")
    );
    host.done("跨片段脱敏")?;
    let v = host.rpc("view.read", json!({}))?;
    assert!(!v.to_string().contains("abcdefghijklmno"));
    let task = host.send("已发出后断开")?;
    host.wait(&task, "unknown")?;
    host.stop()?;
    host.start()?;
    host.wait(&task, "unknown")?;
    assert_eq!(
        host.claude_requests()?
            .iter()
            .filter(|f| f["op"] == "dispatch")
            .count(),
        2
    );
    let db = host.db()?;
    assert_eq!(
        one(
            &db,
            "SELECT count(*) n FROM events WHERE instr(data,'abcdefghijklmno')>0",
            []
        )?["n"],
        0
    );
    host.stop()
}

#[test]
fn absent_session_rebuilds_once_after_identity_check() -> Result<()> {
    let mut host = Host::new(false)?;
    for (provider, model) in [("codex", "test"), ("claude", "claude-fixture")] {
        host.select(provider, model, "low")?;
        let source = host.done("核对原始材料")?;
        let db = host.db()?;
        let current = || -> Result<String> {
            Ok(db.query_row(
                "SELECT session_id FROM sessions WHERE provider=? AND member_id='co-1'",
                [provider],
                |r| r.get(0),
            )?)
        };
        let before = current()?;
        host.stop()?;
        let ext = if provider == "codex" { "json" } else { "jsonl" };
        let file = host
            .root
            .join("native")
            .join(provider)
            .join("core/co-1")
            .join(format!("{before}.{ext}"));
        fs::remove_file(file)?;
        host.start()?;
        let id = host.done("按原决定继续")?;
        assert_ne!(before, current()?);
        let rows = query(
            &db,
            "SELECT state FROM attempts WHERE task_id=? ORDER BY rowid",
            [&id],
        )?;
        assert_eq!(
            json!(rows),
            json!([{"state":"unissued"},{"state":"delivered"}])
        );
        let log = one(
            &db,
            "SELECT data FROM events WHERE kind='session.rebuilt' AND task_id=?",
            [&id],
        )?;
        assert_eq!(parsed(field(&log, "data"))["previous"], before);
        assert_eq!(
            one(
                &db,
                "SELECT count(*) n FROM messages WHERE task_id=? AND kind='answer'",
                [source]
            )?["n"],
            1
        );
    }
    host.stop()
}

#[test]
fn changed_codex_tools_have_one_successor_and_do_not_change_identity() -> Result<()> {
    let mut host = Host::new(false)?;
    host.done("交接")?;
    host.stop()?;
    let db = open(&host.root)?;
    let old = one(
        &db,
        "SELECT session_id,identity FROM sessions WHERE member_id='re-1'",
        [],
    )?;
    event(
        &db,
        "session",
        "",
        "re-1",
        json!({"session":old["session_id"],"tool_schema":"旧工具结构","provider":"codex"}),
    )?;
    host.start()?;
    host.done("交接")?;
    let updated = one(
        &db,
        "SELECT session_id,identity FROM sessions WHERE member_id='re-1'",
        [],
    )?;
    assert_ne!(old["session_id"], updated["session_id"]);
    assert_eq!(old["identity"], updated["identity"]);
    host.done("交接")?;
    assert_eq!(
        one(
            &db,
            "SELECT count(*) n FROM events WHERE kind='session.rebuilt' AND member_id='re-1'",
            []
        )?["n"],
        1
    );
    host.done("停用研究成员")?;
    host.wait_for_researcher_cleanup()?;
    assert!(!host.root.join("native/codex/core/re-1").exists());
    let log = fs::read_to_string(host.dir.path().join("requests.jsonl"))?;
    let deletes = log
        .lines()
        .filter(|s| s.contains("\"thread/delete\""))
        .count();
    assert_eq!(deletes, 2);
    host.stop()
}

#[test]
#[ignore = "在独立数据中模拟旧身份摘要，与两个官方客户端实际登录比对，不切换本机账号"]
fn live_different_identity_blocks_new_turn() -> Result<()> {
    let mut host = Host::new(true)?;
    host.stop()?;
    let providers = [("codex", ""), ("claude", "sonnet")];
    // 只在停服的临时目录设置旧会话定位。不得查取、复制或改写账户凭据。
    {
        let db = open(&host.root)?;
        for (provider, _) in providers {
            db.execute(
                "INSERT INTO sessions(member_id,provider,session_id,identity,updated_at)
              VALUES('co-1',?,?,?,?)",
                params![
                    provider,
                    uuid::Uuid::new_v4().to_string(),
                    sha(id("旧身份")),
                    now()
                ],
            )?;
        }
    }
    host.start()?;
    let db = host.db()?;
    for (provider, model) in providers {
        host.select(provider, model, "low")?;
        let id = host.send("核对当前身份")?;
        host.wait(&id, "waiting")?;
        let code = one(
            &db,
            "SELECT json_extract(data,'$.code') code FROM events WHERE task_id=? AND kind='failed'",
            [&id],
        )?;
        assert_eq!(code["code"], "account_changed");
        let actions = one(
            &db,
            "SELECT count(*) n FROM events WHERE task_id=? AND kind IN('turn.intent','session','accepted','usage')",
            [&id],
        )?;
        assert_eq!(actions["n"], 0);
        println!("{provider} 登录与旧身份不符，未向模型派发");
    }
    host.stop()
}

fn goal_sessions(provider: &str, live: bool) -> Result<()> {
    let mut host = Host::new(live)?;
    host.stop()?;
    let db = open(&host.root)?;
    for key in ["A", "B"] {
        db.execute(r#"INSERT INTO goals(id,name,goal,grant_json,origin_id,created_at,updated_at) VALUES(?1,?1,'会话隔离核对','{"roots":[]}','',?2,?2)"#,params![key,now()])?;
    }
    let model = match (provider, live) {
        ("claude", true) => "sonnet",
        ("claude", false) => "claude-fixture",
        _ => "",
    };
    db.execute(
        "UPDATE settings SET provider=?,model=?,effort='low'",
        params![provider, model],
    )?;
    host.start()?;
    let send = |h: &Host, key: &str, text: &str| -> Result<String> {
        let r = h.rpc(
            "message.send",
            json!({"request_id":id("Q"),"text":text,"goal_id":key,"media":[]}),
        )?;
        Ok(required(&r, "task_id")?.into())
    };
    let marker = id("one");
    let other = id("two");
    let a = send(
        &host,
        "A",
        &format!("本次会话的校验词是 {marker}，压缩后仍要记住。只回复「已记」，不要使用工具。"),
    )?;
    let b = send(
        &host,
        "B",
        &format!("本次会话的校验词是 {other}，只回复「已记」，不要使用工具。"),
    )?;
    let usage = || -> Result<()> {
        let report=query(&db,"SELECT t.goal_id,a.id,a.session_id,a.state,a.created_at,a.ended_at,a.model,a.effort,
            (SELECT count(*) FROM events e WHERE e.attempt_id=a.id AND e.kind='compacted') compacted,
            (SELECT sum(json_extract(e.data,'$.usage.delta.totalTokens')) FROM events e WHERE e.attempt_id=a.id AND e.kind='usage') tokens
            FROM attempts a JOIN tasks t ON t.id=a.task_id ORDER BY a.rowid",[])?;
        println!("回合与用量 {}", json!(report));
        Ok(())
    };
    let verify = || -> Result<Vec<Value>> {
        query(
            &db,
            "SELECT goal_id,session_id FROM sessions WHERE member_id='co-1' ORDER BY goal_id",
            [],
        )
    };
    let mut paths = Vec::new();
    let run = (|| -> Result<()> {
        host.wait(&a, "done")?;
        host.wait(&b, "done")?;
        let prior = verify()?;
        ensure!(
            prior.len() == 2 && prior[0]["session_id"] != prior[1]["session_id"],
            "会话号没有分开"
        );
        let parallel = one(
            &db,
            "SELECT max(created_at)<min(ended_at) overlap FROM attempts",
            [],
        )?;
        ensure!(parallel["overlap"] == 1, "未观察到并行");
        for row in &prior {
            let home =
                e0d::goals::home(&host.root, provider, "core", "co-1", field(row, "goal_id"));
            ensure!(home.is_dir(), "配置根不存在");
            if live && provider == "claude" {
                let ledger: Value = serde_json::from_slice(&fs::read(
                    home.join(format!("{}.json", field(row, "session_id"))),
                )?)?;
                let path = PathBuf::from(required(&ledger, "transcript")?);
                ensure!(
                    path.exists() && ledger["cwd"] == json!(home.join("cwd")),
                    "实际会话不在登记位置"
                );
                paths.push(path);
            }
        }
        if paths.len() == 2 {
            ensure!(
                paths[0].parent() != paths[1].parent(),
                "客户端使用了相同目录"
            );
        }
        host.stop()?;
        db.execute("UPDATE sessions SET compact=1 WHERE goal_id='A'", [])?;
        host.start()?;
        let third = send(
            &host,
            "A",
            "只回复上次本会话的完整校验词，不要使用工具，不要解释。",
        )?;
        host.wait(&third, "done")?;
        ensure!(prior == verify()?, "没有原号接续");
        let answer = one(
            &db,
            "SELECT text FROM messages WHERE task_id=? AND role='core'",
            [&third],
        )?;
        if live {
            ensure!(
                field(&answer, "text").contains(&marker)
                    && !field(&answer, "text").contains(&other),
                "没有准确返回本目标校验词"
            );
        }
        ensure!(
            one(
                &db,
                "SELECT count(*) n FROM events WHERE kind='compacted' AND goal_id='A'",
                []
            )?["n"]
                == 1,
            "未取得压缩回执"
        );
        Ok(())
    })();
    usage()?;
    if host.child.is_none() {
        host.start()?;
    }
    for key in ["A", "B"] {
        host.rpc("work.control",json!({"id":key,"rev":1,"request_id":id("end"),"action":"terminate","reason":"核对结束"}))?;
        let deadline = Instant::now() + Duration::from_secs(55);
        while verify()?.iter().any(|r| r["goal_id"] == key) {
            ensure!(Instant::now() < deadline, "会话未删除");
            thread::sleep(Duration::from_millis(100));
        }
        if key == "A" && run.is_ok() {
            ensure!(verify()?.len() == 1, "另一目标被清理");
        }
    }
    ensure!(paths.iter().all(|p| !p.exists()), "Claude 会话原件仍在");
    println!(
        "清理记录 {}",
        one(
            &db,
            "SELECT count(*) n FROM events WHERE kind='goal.sessions_deleted'",
            []
        )?
    );
    host.stop()?;
    run
}
#[test]
fn parallel_goal_sessions() -> Result<()> {
    for provider in ["codex", "claude"] {
        goal_sessions(provider, false)?;
    }
    Ok(())
}
#[test]
#[ignore = "隔离库实测，每家两个并发回合、一次压缩及一次续接"]
fn live_goal_sessions() -> Result<()> {
    let provider = std::env::var("E0_TEST_PROVIDER")?;
    ensure!(
        matches!(provider.as_str(), "codex" | "claude"),
        "未指定受测客户端"
    );
    goal_sessions(&provider, true)
}

#[test]
fn health_does_not_reply_or_reissue_after_restart() -> Result<()> {
    let mut host = Host::new(false)?;
    let task = host.done("体检的普通答复")?;
    host.stop()?;
    let db = open(&host.root)?;
    db.execute("UPDATE health_checks SET at=?", [now() - 31 * 60000])?;
    host.start()?;
    let limit = Instant::now() + Duration::from_secs(15);
    let check = loop {
        if let Some(t) = query(&db, "SELECT id FROM tasks WHERE origin='health'", [])?.first() {
            break field(t, "id").to_string();
        }
        ensure!(Instant::now() < limit, "未调度体检");
        thread::sleep(Duration::from_millis(100));
    };
    host.wait(&check, "done")?;
    assert!(
        one(
            &db,
            "SELECT id FROM events WHERE kind='health.reviewed' AND member_id='ch-1'",
            []
        )
        .is_ok()
    );
    assert_eq!(
        one(
            &db,
            "SELECT count(*) n FROM messages WHERE task_id<>?",
            [task]
        )?["n"],
        0
    );
    host.stop()?;
    host.start()?;
    host.done("下一条普通答复")?;
    host.stop()?;
    assert_eq!(
        one(&db, "SELECT count(*) n FROM jobs WHERE kind='health'", [])?["n"],
        1
    );
    Ok(())
}

#[cfg(target_os = "macos")]
#[test]
fn both_clients_audit_each_code_mode_step() -> Result<()> {
    for provider in ["codex", "claude"] {
        let mut host = Host::new(false)?;
        if provider == "claude" {
            host.select("claude", "claude-fixture", "low")?;
        }
        let task = host.done("隔离编排")?;
        let db = host.db()?;
        let rows=query(&db,"SELECT json_extract(data,'$.item.tool') op,json_extract(data,'$.item.success') ok
            FROM events WHERE task_id=? AND kind='receipt' AND json_extract(data,'$.item.parent_tool_use_id') IS NOT NULL ORDER BY seq",[&task])?;
        assert_eq!(
            json!(rows),
            json!([{"op":"e0_record_search","ok":1},{"op":"e0_record_read","ok":1},{"op":"e0_member_message","ok":0}])
        );
        assert_eq!(
            one(
                &db,
                "SELECT text FROM messages WHERE task_id=? AND role='core'",
                [&task]
            )?["text"],
            "隔离编排已核对"
        );
        host.stop()?;
    }
    Ok(())
}

#[test]
fn cached_accounts_are_immediate_coalesced_and_refreshed_without_credentials() -> Result<()> {
    let mut host = Host::new(false)?;
    let path = host.dir.path().join("requests.jsonl");
    let control = path.with_extension("jsonl.catalog");
    let calls = || {
        Ok::<_, anyhow::Error>(
            fs::read_to_string(&path)
                .unwrap_or_default()
                .lines()
                .filter(|s| s.contains("\"account/read\""))
                .count(),
        )
    };
    let list =
        |h: &Host, force: bool| h.rpc("models.list", json!({"provider":"codex","force":force}));
    let wait = |h: &Host, test: fn(&Value) -> bool| -> Result<Value> {
        let start = Instant::now();
        loop {
            let item = list(h, false)?;
            if test(&item) {
                return Ok(item);
            }
            ensure!(
                start.elapsed() < Duration::from_secs(5),
                "等待核对记录超时 {item}"
            );
            thread::sleep(Duration::from_millis(20));
        }
    };
    let initial = wait(&host, |v| v["checked_at"].is_number())?;
    assert_eq!(calls()?, 1);
    assert_eq!(initial["limits"]["primary"]["usedPercent"], 4);
    for _ in 0..8 {
        let start = Instant::now();
        assert_eq!(list(&host, false)?["account_tag"], initial["account_tag"]);
        assert!(start.elapsed() < Duration::from_millis(200));
    }
    assert_eq!(calls()?, 1);
    fs::write(
        &control,
        json!({"who":"测试用户二","plan":"team","used":19,"userMs":500}).to_string(),
    )?;
    let start = Instant::now();
    for _ in 0..5 {
        assert_eq!(list(&host, true)?["account_tag"], initial["account_tag"]);
    }
    let changed = wait(&host, |v| v["limits"]["primary"]["usedPercent"] == 19)?;
    assert!(start.elapsed() < Duration::from_millis(2500));
    assert_eq!(calls()?, 2);
    assert_ne!(initial["account_tag"], changed["account_tag"]);
    assert_eq!(changed["account"], "已登录 · ChatGPT team");
    assert_eq!(changed["models"][1]["name"], "校验模型");
    assert!(!changed.to_string().contains("测试用户二"));
    let stored = one(
        &host.db()?,
        "SELECT summary FROM client_checks WHERE provider='codex'",
        [],
    )?;
    assert!(!stored.to_string().contains("禁止入库"));
    assert!(!stored.to_string().contains("测试用户二"));
    let events = host.rpc(
        "events.subscribe",
        json!({"dataset":"测试","cursor":0,"offset":0}),
    )?;
    assert!(
        events["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "models.updated" && e["data"]["provider"] == "codex")
    );
    host.select("codex", "test", "low")?;
    assert_eq!(calls()?, 3, "保存仍需现场核对");
    host.done("演练额度通知")?;
    assert!(calls()? >= 4, "开工仍需现场核对");
    let updated = wait(&host, |v| v["limits"]["primary"]["usedPercent"] == 43)?;
    assert!(
        updated["quota_updated_at"].as_i64().unwrap() > updated["checked_at"].as_i64().unwrap()
    );
    host.send("演练登录通知")?;
    let new = wait(&host, |v| {
        v["account"] == "已登录 · ChatGPT enterprise"
            && v["limits"]["primary"]["usedPercent"] == 8
            && v["models"][1]["id"] == "test"
    })?;
    assert_ne!(updated["account_tag"], new["account_tag"]);
    host.stop()?;
    host.start()?;
    let warm = list(&host, false)?;
    assert_eq!(warm["account_tag"], new["account_tag"]);
    Ok(())
}

#[test]
fn changing_account_during_a_refresh_gets_the_new_models_and_quota() -> Result<()> {
    for (message, old_refresh) in [("并发换号", true), ("并发额度", false)] {
        let host = Host::new(false)?;
        let file = |key: &str| host.dir.path().join(format!("requests.jsonl.{key}"));
        let wait = |key: &str| -> Result<()> {
            let start = Instant::now();
            while !file(key).exists() {
                ensure!(
                    start.elapsed() < Duration::from_secs(6),
                    "未到达并发步骤 {key}"
                );
                thread::sleep(Duration::from_millis(15));
            }
            Ok(())
        };
        fs::write(
            file("catalog"),
            json!({"who":"原身份","plan":"team","used":1}).to_string(),
        )?;
        host.select("codex", "test", "low")?;
        host.send(message)?;
        wait("ready")?;
        let (who, used) = if old_refresh {
            ("原身份", 1)
        } else {
            ("新身份", 8)
        };
        fs::write(
            file("catalog"),
            json!({"who":who,"plan":"team","used":used,"userMs":820,"gate":true}).to_string(),
        )?;
        let list = |force| host.rpc("models.list", json!({"provider":"codex","force":force}));
        let prior = list(true)?;
        wait("catalog.running")?;
        fs::write(file("go"), "")?;
        let start = Instant::now();
        loop {
            let result = list(false)?;
            if result["account_tag"] != prior["account_tag"]
                && result["limits"]["primary"]["usedPercent"] == 8
                && result["models"][1]["id"] == "test"
            {
                assert_eq!(result["account"], prior["account"]);
                break;
            }
            ensure!(
                start.elapsed() < Duration::from_secs(4),
                "{message}后模型或额度被旧核对覆盖 {result}"
            );
            thread::sleep(Duration::from_millis(25));
        }
    }
    Ok(())
}

#[test]
fn a_late_manual_account_check_takes_priority_over_an_older_member_probe() -> Result<()> {
    let host = Host::new(false)?;
    let config = host.dir.path().join("requests.jsonl.catalog");
    let write = |name: &str, used: i64, delay: i64| {
        fs::write(
            &config,
            json!({
                "who":name,"plan":"team","used":used,"userMs":delay,"gate":delay>300,
            })
            .to_string(),
        )
    };
    write("甲", 2, 150)?;
    host.select("codex", "test", "low")?;
    write("甲", 3, 750)?;
    host.send("协调者挂起")?;
    let start = Instant::now();
    while !host
        .dir
        .path()
        .join("requests.jsonl.catalog.running")
        .exists()
    {
        ensure!(start.elapsed() < Duration::from_secs(5), "成员未开始核对");
        thread::sleep(Duration::from_millis(20));
    }
    write("乙", 52, 1200)?;
    let list = |force| host.rpc("models.list", json!({"provider":"codex","force":force}));
    let old = list(true)?;
    let start = Instant::now();
    loop {
        let current = list(false)?;
        if current["limits"]["primary"]["usedPercent"] == 52 {
            assert_ne!(old["account_tag"], current["account_tag"]);
            break;
        }
        ensure!(
            start.elapsed() < Duration::from_secs(3),
            "较早的成员核对取消了用户主动刷新 {current}"
        );
        thread::sleep(Duration::from_millis(30));
    }
    Ok(())
}

#[test]
fn claude_login_failure_refreshes_warm_account_before_expiry() -> Result<()> {
    for change in ["changed", "expired"] {
        let host = Host::new(false)?;
        host.select("claude", "claude-fixture", "low")?;
        host.done("保留会话")?;
        let list = || host.rpc("models.list", json!({"provider":"claude"}));
        let original = list()?;
        assert!(original["account_tag"].is_string());
        fs::write(host.dir.path().join(format!("claude.jsonl.{change}")), "")?;
        let task = host.send("不可分派给新身份")?;
        host.wait(&task, "waiting")?;
        let start = Instant::now();
        loop {
            let refreshed = list()?;
            if refreshed["account_tag"] != original["account_tag"] {
                assert_eq!(refreshed["logged_in"], change == "changed");
                assert_eq!(
                    refreshed["models"].as_array().unwrap().is_empty(),
                    change == "expired"
                );
                break;
            }
            ensure!(
                start.elapsed() < Duration::from_millis(2500),
                "身份变化后未更新"
            );
            thread::sleep(Duration::from_millis(25));
        }
        assert_eq!(
            host.claude_requests()?
                .iter()
                .filter(|v| v["op"] == "dispatch")
                .count(),
            1
        );
    }
    Ok(())
}

#[test]
fn partial_account_probe_keeps_models_and_never_persists_client_errors() -> Result<()> {
    let host = Host::new(false)?;
    let provider = json!({"provider":"codex"});
    let control = host.dir.path().join("requests.jsonl.catalog");
    host.select("codex", "test", "low")?;
    for error in ["account/rateLimits/read", "account/read"] {
        let prior = host.rpc("models.list", provider.clone())?;
        fs::write(&control,json!({"screen":true,"who":"新身份","plan":"隔离套餐","title":"离线机型","userMs":25,"quotaMs":30,"error":error}).to_string())?;
        host.rpc("models.list", json!({"provider":"codex","force":true}))?;
        let start = Instant::now();
        let record = loop {
            let row = host.rpc("models.list", provider.clone())?;
            if row["checked_at"] != prior["checked_at"] {
                break row;
            }
            ensure!(start.elapsed() < Duration::from_secs(4), "未完成核对");
            thread::sleep(Duration::from_millis(25));
        };
        if error == "account/rateLimits/read" {
            assert_eq!(record["logged_in"], true);
            assert_eq!(record["models"][1]["name"], "离线机型");
            assert_eq!(record["quota_known"], false);
            assert!(host.select("codex", "test", "low").is_err());
        } else {
            assert_eq!(record["available"], false);
        }
        assert!(!record.to_string().contains("错误标记"));
        let saved = one(
            &host.db()?,
            "SELECT summary FROM client_checks WHERE provider='codex'",
            [],
        )?;
        assert!(!saved.to_string().contains("错误标记"));
    }
    Ok(())
}

#[test]
fn manual_check_during_automatic_warmup_runs_one_fresh_read() -> Result<()> {
    let mut host = Host::new(false)?;
    host.select("codex", "test", "low")?;
    host.stop()?;
    let log = host.dir.path().join("requests.jsonl");
    let control = log.with_extension("jsonl.catalog");
    let ready = log.with_extension("jsonl.catalog.running");
    fs::write(&log, "")?;
    fs::write(
        &control,
        json!({"who":"预热身份","plan":"旧套餐","gate":true,"userMs":3650,"quotaMs":1350,"used":10}).to_string(),
    )?;
    host.start()?;
    let start = Instant::now();
    while !ready.exists() {
        ensure!(start.elapsed() < Duration::from_secs(5), "预热未到达");
        thread::sleep(Duration::from_millis(20));
    }
    let prior = host.rpc("models.list", json!({"provider":"codex"}))?;
    assert!(prior["account_tag"].is_string());
    thread::sleep(Duration::from_millis(200));
    fs::write(
        &control,
        json!({"who":"新身份","plan":"新套餐","used":20,"userMs":1650,"quotaMs":1350}).to_string(),
    )?;
    let start = Instant::now();
    for _ in 0..5 {
        let cached = host.rpc("models.list", json!({"provider":"codex","force":true}))?;
        assert_eq!(cached["account_tag"], prior["account_tag"]);
    }
    loop {
        let row = host.rpc("models.list", json!({"provider":"codex"}))?;
        if row["account"] == "已登录 · ChatGPT 新套餐" {
            assert_eq!(row["limits"]["primary"]["usedPercent"], 20);
            assert_ne!(row["account_tag"], prior["account_tag"]);
            break;
        }
        assert_eq!(row["account_tag"], prior["account_tag"]);
        ensure!(
            start.elapsed() < Duration::from_secs(7),
            "手动刷新被预热吞掉"
        );
        thread::sleep(Duration::from_millis(25));
    }
    assert!(
        start.elapsed() < Duration::from_millis(2500),
        "等待预热导致换号超时 {:?}",
        start.elapsed()
    );
    assert_eq!(
        fs::read_to_string(log)?.matches("\"account/read\"").count(),
        2
    );
    Ok(())
}

// 独立进程给运行时注入已过期的缓存，跳过启动预热，无需修改全局时间或等待一分钟。
#[test]
fn manual_check_during_automatic_expiry_replaces_old_claude_check() -> Result<()> {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let Some(root) = std::env::var_os("E0_EXPIRED_CHECK") else {
        let tmp = tempfile::tempdir()?;
        let status = Command::new(std::env::current_exe()?)
            .args([
                "--exact",
                "manual_check_during_automatic_expiry_replaces_old_claude_check",
                "--nocapture",
            ])
            .env("E0_EXPIRED_CHECK", tmp.path())
            .env("HOME", tmp.path())
            .env("E0_CODEX_BIN", fixtures.join("codex.cjs"))
            .env("E0_CLAUDE_BRIDGE", fixtures.join("claude.cjs"))
            .env("E0_CLAUDE_LOG", tmp.path().join("claude.jsonl"))
            .status()?;
        ensure!(status.success(), "过期核对未及时切换");
        return Ok(());
    };
    let root = PathBuf::from(root);
    assert_eq!(
        PathBuf::from(std::env::var_os("E0_CLAUDE_BRIDGE").unwrap()),
        fixtures.join("claude.cjs")
    );
    let log = root.join("claude.jsonl");
    let slow = root.join("claude.jsonl.slow");
    fs::write(&slow, "")?;
    let store = Store::create(&root.join("data"))?;
    let old =
        json!({"provider":"claude","account_tag":"旧缓存","models":[],"checked_at":now()-61_000});
    store.write(|db| {
        db.execute(
            "INSERT INTO client_checks(provider,summary) VALUES('claude',?)",
            [old.to_string()],
        )?;
        Ok(())
    })?;
    let rt = e0d::runtime::Runtime::new(store, Default::default())?;
    let list = |force| {
        e0d::api::handle(
            &rt,
            "models.list",
            &json!({"provider":"claude","force":force}),
        )
    };
    assert_eq!(list(false)?, old);
    let started = Instant::now();
    while !fs::read_to_string(&log)
        .unwrap_or_default()
        .contains("\"catalog\"")
    {
        ensure!(
            started.elapsed() < Duration::from_secs(5),
            "过期记录未触发后台核对"
        );
        thread::sleep(Duration::from_millis(20));
    }
    thread::sleep(Duration::from_millis(200));
    fs::write(root.join("claude.jsonl.changed"), "")?;
    fs::remove_file(slow)?;
    let started = Instant::now();
    assert_eq!(list(true)?, old);
    loop {
        let current = list(false)?;
        if current["account"] == "已登录 · Claude 测试订阅" {
            assert_eq!(current["account_tag"], sha(sha("新离线身份"))[..8]);
            break;
        }
        assert_eq!(current, old);
        ensure!(started.elapsed() < Duration::from_secs(6), "手动核对未完成");
        thread::sleep(Duration::from_millis(20));
    }
    assert!(
        started.elapsed() < Duration::from_millis(2500),
        "等待过期核对导致换号超时 {:?}",
        started.elapsed()
    );
    assert_eq!(fs::read_to_string(log)?.matches("\"catalog\"").count(), 2);
    Ok(())
}

#[test]
fn claude_turn_quota_follows_verified_identity_across_probes_and_restart() -> Result<()> {
    let mut host = Host::new(false)?;
    let list = |host: &Host| host.rpc("models.list", json!({"provider":"claude"}));
    let probe = |host: &Host| -> Result<Value> {
        let before = list(host)?;
        host.rpc("models.list", json!({"provider":"claude","force":true}))?;
        let start = Instant::now();
        loop {
            let record = list(host)?;
            if record["checked_at"] != before["checked_at"] {
                return Ok(record);
            }
            ensure!(
                start.elapsed() < Duration::from_secs(4),
                "等待 Claude 核对超时"
            );
            thread::sleep(Duration::from_millis(15));
        }
    };
    host.select("claude", "claude-fixture", "low")?;
    let first = list(&host)?;
    assert_eq!(first["quota_known"], false);
    host.done("周窗口样本")?;
    assert_eq!(list(&host)?["quota_known"], false);
    host.done("核对正式额度")?;
    let updated = list(&host)?;
    assert_eq!(updated["quota_known"], true);
    assert_eq!(updated["account_tag"], first["account_tag"]);
    assert_eq!(
        updated["limits"],
        json!({"primary":{"usedPercent":29.1,"resetsAt":1900001234,"windowDurationMins":300}})
    );
    assert!(updated["quota_updated_at"].is_number());
    assert_eq!(probe(&host)?["limits"], updated["limits"]);
    host.stop()?;
    host.start()?;
    assert_eq!(list(&host)?["limits"], updated["limits"]);
    assert_eq!(probe(&host)?["limits"], updated["limits"]);
    let task = host.send("等候正式额度")?;
    let start = Instant::now();
    while !host
        .claude_requests()?
        .iter()
        .any(|v| v["op"] == "run" && field(v, "prompt").ends_with("等候正式额度"))
    {
        ensure!(
            start.elapsed() < Duration::from_secs(5),
            "等待 Claude 派发超时"
        );
        thread::sleep(Duration::from_millis(20));
    }
    fs::write(host.dir.path().join("claude.jsonl.changed"), "")?;
    let changed = probe(&host)?;
    assert_ne!(changed["account_tag"], first["account_tag"]);
    assert_eq!(changed["quota_known"], false);
    fs::write(host.dir.path().join("claude.jsonl.release"), "")?;
    host.wait(&task, "done")?;
    assert_eq!(
        list(&host)?["quota_known"],
        false,
        "换号后旧回合的额度不应写入"
    );
    assert!(list(&host)?["limits"].is_null());
    Ok(())
}

#[test]
fn local_usage_reaches_both_meters_but_not_team_events_tasks_or_subscriptions() -> Result<()> {
    use std::io::Write;
    let host = Host::new(false)?;
    let get = |kind: &str, scope: &str| host.rpc("view.read", json!({"kind":kind,"scope":scope}));
    let cursor = host.rpc("status", json!({}))?["cursor"].clone();
    let projects = host.dir.path().join(".claude/projects/isolated/subagents");
    let sessions = host.dir.path().join(".codex/sessions/2026/12/28");
    fs::create_dir_all(&projects)?;
    fs::create_dir_all(&sessions)?;
    let log = sessions.join("rollout-sample.jsonl");
    let stamp = chrono::Utc::now().to_rfc3339();
    let usage = |total: i64| {
        json!({"timestamp":stamp,"type":"event_msg","payload":{"type":"token_count","info":{
        "last_token_usage":{"input_tokens":100,"cached_input_tokens":60,"output_tokens":20,"reasoning_output_tokens":10,"total_tokens":120},
        "total_token_usage":{"total_tokens":total}}}})
    };
    let mut file = fs::File::create(&log)?;
    writeln!(
        file,
        "{}",
        json!({"type":"session_meta","payload":{"id":"only-this-session"}})
    )?;
    writeln!(
        file,
        "{}",
        json!({"type":"turn_context","payload":{"model":"gpt-6.3-astra"}})
    )?;
    writeln!(file, "{}\n{}", usage(120), usage(120))?;
    let message = |cwd: PathBuf, id: &str| {
        json!({"type":"assistant","timestamp":stamp,"sessionId":if id=="e0" {"member-owned"}else{"test-session"},"cwd":cwd,
        "requestId":id,"message":{"model":"claude-sonnet-4-6","content":"不得提取的对话内容","id":"message-id","usage":{
            "input_tokens":11,"output_tokens":13,"cache_creation_input_tokens":7,"cache_read_input_tokens":9}}})
    };
    let sample = message(host.dir.path().join("elsewhere"), "request-id");
    fs::write(
        projects.join("agent-one.jsonl"),
        format!("{sample}\n{sample}\n"),
    )?;
    fs::write(
        projects.join("agent-e0.jsonl"),
        format!("{}\n", message(host.root.join("work"), "e0")),
    )?;
    let wait = |count: u64| -> Result<Value> {
        let start = Instant::now();
        loop {
            let meter = get("meter", "work")?;
            let tokens = |v: &Value| {
                v["hours"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|r| r["tokens"].as_u64().unwrap())
                    .sum::<u64>()
            };
            if tokens(&meter) == count {
                let drawer = get("meter", "monitor")?;
                assert_eq!(meter["hours"], drawer["hours"]);
                assert_eq!(meter["lifetime"], drawer["lifetime"]);
                return Ok(meter);
            }
            ensure!(
                start.elapsed() < Duration::from_secs(5),
                "用量未按时送达，期望 {count}，实际 {}",
                tokens(&meter)
            );
            thread::sleep(Duration::from_millis(50));
        }
    };
    let meter = wait(160)?;
    let hours = meter["hours"].as_array().unwrap();
    assert_eq!(hours.len(), 2);
    let claude = hours
        .iter()
        .find(|row| row["provider"] == "claude")
        .unwrap();
    assert_eq!(
        (
            claude["input"].as_u64(),
            claude["cached"].as_u64(),
            claude["output"].as_u64()
        ),
        (Some(27), Some(9), Some(13))
    );
    assert_eq!(claude["requests"], 1);
    assert!((meter["lifetime"].as_f64().unwrap() - 0.0013957).abs() < 1e-10);
    writeln!(file, "{}", usage(240))?;
    let appended = wait(280)?;
    assert_eq!(
        appended["minutes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s.as_u64().unwrap())
            .sum::<u64>(),
        280
    );
    writeln!(
        file,
        "{}",
        json!({"type":"turn_context","payload":{"model":"gpt-not-priced"}})
    )?;
    writeln!(file, "{}", usage(360))?;
    let unknown = wait(400)?;
    assert_eq!(
        unknown["lifetime_spend"]["missing_models"],
        json!(["codex|gpt-not-priced"])
    );
    assert!(unknown["lifetime"].is_null());
    assert!(
        unknown["hours"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r.get("member_id").is_none() && r.get("group_id").is_none())
    );
    assert_eq!(get("resources", "monitor")?["resources"], json!([]));
    assert!(
        !get("weekly", "monitor")?
            .to_string()
            .contains("gpt-6.3-astra")
    );
    assert_eq!(host.rpc("status", json!({}))?["cursor"], cursor);
    let events = host.rpc(
        "events.subscribe",
        json!({"dataset":"测试","cursor":cursor,"offset":0}),
    )?;
    assert!(
        events["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "meter.updated" && e["seq"] == 0 && e["data"] == json!({}))
    );
    Ok(())
}

#[test]
fn egress_pauses_both_clients_without_retry_and_recovers_in_place() -> Result<()> {
    let mut host = Host::new(false)?;
    host.stop()?;
    let dir = host.dir.path().join("trace");
    fs::create_dir(&dir)?;
    let proxy = "http://127.0.0.1:9080";
    fs::write(dir.join("proxy"), proxy)?;
    let trace = |c: &str, a: &str| -> Result<()> {
        for (domain, code) in [("chatgpt.com", c), ("api.anthropic.com", a)] {
            fs::write(dir.join(domain), format!("h={domain}\nloc={code}\n"))?;
        }
        Ok(())
    };
    trace("CN", "CN")?;
    host.start()?;
    let db = host.db()?;
    let wait = |label: &str, condition: &dyn Fn() -> bool| -> Result<()> {
        let deadline = Instant::now() + Duration::from_secs(15);
        while !condition() {
            ensure!(Instant::now() < deadline, "未等到{label}");
            thread::sleep(Duration::from_millis(60));
        }
        Ok(())
    };
    let warning = || {
        db.query_row("SELECT warning FROM model_egress", [], |r| {
            r.get::<_, String>(0)
        })
        .unwrap()
    };
    wait("两家都暂停", &|| warning().contains("在 CN"))?;
    assert_eq!(
        host.rpc("view.read", json!({}))?["model_warning"],
        warning()
    );
    let claim = || {
        host.rpc(
            "notice.receipt",
            json!({"message_id":"model.egress","warning":warning(),"receipt":"notified"}),
        )
    };
    assert_eq!(claim()?["claimed"], true);
    assert_eq!(claim()?["claimed"], false);
    let task = host.send("网络不可用时排队")?;
    let attempts = |id: &str| {
        db.query_row("SELECT count(*) FROM attempts WHERE task_id=?", [id], |r| {
            r.get::<_, i64>(0)
        })
        .unwrap()
    };
    host.done("记住：本地指令仍可用")?;
    trace("HK", "HK")?;
    wait("香港暂停", &|| warning().contains("在 HK"))?;
    assert_eq!(claim()?["claimed"], false);
    for p in ["codex", "claude"] {
        let catalogue = host.rpc("models.list", json!({"provider":p,"force":true}))?;
        assert_eq!(catalogue["paused"], true);
        assert_ne!(catalogue["checking"], true);
    }
    trace("", "")?;
    wait("回显无效", &|| warning().contains("无法核对"))?;
    assert_eq!(attempts(&task), 0);
    for name in ["codex.proxy", "claude.proxy"] {
        assert!(!dir.join(name).exists(), "阻止了目录访问")
    }
    trace("US", "HK")?;
    wait("分别核对", &|| {
        warning().contains("Claude") && warning().contains("HK")
    })?;
    host.wait(&task, "done")?;
    assert_eq!(attempts(&task), 1);
    assert!(!dir.join("claude.proxy").exists());
    trace("US", "US")?;
    wait("两家恢复", &|| warning().is_empty())?;
    for (name, model) in [("codex", "test"), ("claude", "claude-fixture")] {
        host.select(name, model, "low")?;
        let vars: Value = serde_json::from_slice(&fs::read(dir.join(format!("{name}.proxy")))?)?;
        assert_eq!(vars, json!([proxy, proxy, proxy]));
        let task = host.send("等待出口恢复")?;
        wait("已启动客户端", &|| dir.join("running").is_file())?;
        trace("CN", "CN")?;
        wait("客户端暂停", &|| warning().contains("在 CN"))?;
        thread::sleep(Duration::from_millis(400));
        fs::write(dir.join("finish"), "")?;
        thread::sleep(Duration::from_millis(650));
        assert!(
            !dir.join("completed").is_file(),
            "{name} 暂停期间客户端继续工作"
        );
        assert_eq!(
            one(&db, "SELECT state FROM tasks WHERE id=?", [&task])?["state"],
            "running"
        );
        trace("US", "US")?;
        host.wait(&task, "done")?;
        assert!(dir.join("completed").is_file());
        assert_eq!(attempts(&task), 1);
        for f in ["running", "finish", "completed"] {
            fs::remove_file(dir.join(f))?
        }
    }
    host.stop()
}

#[test]
#[cfg_attr(e0_replay_tests, ignore = "需要外层命令沙箱")]
fn coordinator_has_no_shell_and_producer_uses_host_command() -> Result<()> {
    let mut host = Host::new(false)?;
    let task = host.done("短命令验收")?;
    host.check_dispatch(&task)?;
    let receipt=one(&host.db()?,"SELECT member_id,json_extract(data,'$.item.aggregatedOutput') text FROM events WHERE task_id=? AND kind='receipt'
        AND json_extract(data,'$.stage')='completed' AND json_extract(data,'$.host_tool')='e0_command'",[&task])?;
    assert_eq!(receipt, json!({"member_id":"en-1","text":"回合继续"}));
    host.stop()
}

#[test]
#[ignore = "使用正式的单命令三分钟时限，单独运行"]
fn command_timeout_returns_a_failure_and_continues_same_attempt() -> Result<()> {
    let mut host = Host::new(false)?;
    let task = host.send("命令限时验收")?;
    let db = host.db()?;
    let start = Instant::now();
    loop {
        let state = one(&db, "SELECT state FROM tasks WHERE id=?", [&task])?;
        ensure!(
            start.elapsed() < Duration::from_secs(215),
            "限时后没有继续回合"
        );
        if matches!(field(&state, "state"), "done" | "failed" | "unknown") {
            break;
        }
        thread::sleep(Duration::from_millis(250));
    }
    host.wait(&task, "done")?;
    host.check_dispatch(&task)?;
    let calls=query(&db,"SELECT attempt_id,json_extract(data,'$.item.exitCode') code,json_extract(data,'$.item.durationMs') ms,
        json_extract(data,'$.item.aggregatedOutput') output FROM events WHERE task_id=? AND kind='receipt' AND json_extract(data,'$.host_tool')='e0_command'
        AND json_extract(data,'$.stage')='completed' ORDER BY seq",[&task])?;
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0]["attempt_id"], calls[1]["attempt_id"]);
    assert_eq!(calls[0]["code"], 124);
    assert_eq!(calls[0]["output"], "命令被终止，长时间检查请用 e0_check");
    assert!((180000..190000).contains(&calls[0]["ms"].as_i64().unwrap()));
    assert_eq!(calls[1]["code"], 0);
    assert_eq!(calls[1]["output"], "回合继续");
    host.stop()
}

#[test]
#[ignore = "使用正式的累计十五分钟时限，单独运行"]
fn command_budget_is_shared_by_code_and_direct_calls_in_one_turn() -> Result<()> {
    let mut host = Host::new(false)?;
    let task = host.send("累计命令验收")?;
    let db = host.db()?;
    let start = Instant::now();
    loop {
        let state = one(&db, "SELECT state FROM tasks WHERE id=?", [&task])?;
        ensure!(
            start.elapsed() < Duration::from_secs(970),
            "累计限额后没有继续回合"
        );
        if matches!(field(&state, "state"), "done" | "failed" | "unknown") {
            break;
        }
        thread::sleep(Duration::from_millis(500));
    }
    host.wait(&task, "done")?;
    host.check_dispatch(&task)?;
    let calls=query(&db,"SELECT attempt_id,json_extract(data,'$.item.exitCode') code,json_extract(data,'$.item.durationMs') ms,
        json_extract(data,'$.item.error') error FROM events WHERE task_id=? AND kind='receipt' AND json_extract(data,'$.host_tool')='e0_command'
        AND json_extract(data,'$.stage')='completed' ORDER BY seq",[&task])?;
    assert_eq!(calls.len(), 6);
    let nested=query(&db,"SELECT json_extract(data,'$.item.tool') op,json_extract(data,'$.item.success') ok
        FROM events WHERE task_id=? AND kind='receipt' AND json_extract(data,'$.item.parent_tool_use_id') IS NOT NULL",[&task])?;
    assert_eq!(json!(nested), json!([{"op":"e0_command","ok":0}]));
    assert!(
        calls
            .iter()
            .all(|row| row["attempt_id"] == calls[0]["attempt_id"])
    );
    assert!(calls[..5].iter().all(|row| row["code"] == 124));
    let total = calls[..5]
        .iter()
        .map(|row| row["ms"].as_u64().unwrap())
        .sum::<u64>();
    assert!((899995..910000).contains(&total));
    assert!(calls[5]["code"].is_null() && field(&calls[5], "error").contains("15 分钟"));
    host.stop()
}
