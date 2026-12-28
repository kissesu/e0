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
}
impl Host {
    fn new(live: bool) -> Result<Self> {
        let dir = tempfile::Builder::new()
            .prefix("e0-host-")
            .tempdir_in("/tmp")?;
        let root = dir.path().canonicalize()?.join("state");
        let mut host = Self {
            dir,
            root,
            child: None,
            live,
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
                .env("E0_FIXTURE_MODULE", fixtures.join("team.cjs"))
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
                || matches!(field(&t, "state"), "failed" | "unknown" | "waiting")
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
    assert_eq!(reply["member_id"], "re-1");
    assert_eq!(reply["text"], "研究者独立答复");
    assert_eq!(
        one(
            &db,
            "SELECT count(*) n FROM handoffs WHERE recipient='co-1' AND task_id=?",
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
        1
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
fn claude_uses_same_task_semantics_and_isolated_state() -> Result<()> {
    let mut host = Host::new(false)?;
    let cat = host.rpc("models.list", json!({"provider":"claude"}))?;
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
    assert_eq!(result, json!({"text":"研究者已复核","member_id":"re-1"}));
    let frames = host.claude_requests()?;
    let starts: Vec<_> = frames.iter().filter(|f| f["op"] == "run").collect();
    assert_eq!(starts.len(), 3);
    assert!(starts[0]["session"].is_null());
    assert!(
        !starts[0]["prompt"]
            .as_str()
            .unwrap()
            .contains("不可自动传给另一宿主")
    );
    assert_eq!(starts[1]["session"], prior["session_id"]);
    assert!(starts[2]["session"].is_null());
    assert!(
        starts
            .iter()
            .all(|s| s["network"] == true && s["allow_overage"] == true)
    );
    assert_eq!(frames.iter().filter(|f| f["op"] == "dispatch").count(), 3);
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
        "SELECT e.flow_id,e.group_id,e.action_id,e.member_id,e.data,a.provider,a.effort FROM events e JOIN attempts a ON e.attempt_id=a.id WHERE e.task_id=? AND e.kind='receipt'",
        [&file],
    )?;
    assert_eq!(trace["provider"], "claude");
    assert_eq!(trace["group_id"], "core");
    assert_eq!(trace["effort"], "low");
    assert_eq!(trace["member_id"], "co-1");
    assert_eq!(trace["action_id"], "command");
    assert_eq!(parsed(field(&trace, "data"))["item"]["exitCode"], 0);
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
        db.execute(r#"INSERT INTO goals(id,name,goal,grant_json,origin_id,created_at,updated_at) VALUES(?1,?1,'会话隔离核对','{"roots":[],"network":false,"overage":false}','',?2,?2)"#,params![key,now()])?;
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
