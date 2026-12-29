#[path = "fixtures/approval.rs"]
mod approval;
use anyhow::Result;
use e0d::{control, db::*, follow, ingress, ipc::*};
use serde_json::{Value, json};
use std::{
    fs,
    io::BufReader,
    os::unix::{fs::PermissionsExt, net::UnixStream},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};
fn signed_change(
    db: &rusqlite::Connection,
    root: &std::path::Path,
    input: &Value,
) -> Result<Value> {
    approval::seed(db)?;
    let reply = control::apply(db, root, input)?;
    if reply["pending"] == true {
        return e0d::approval::approve(db, root, &approval::sign(db, &reply)?);
    }
    Ok(reply)
}
fn setup() -> Result<(tempfile::TempDir, Store)> {
    let tmp = tempfile::Builder::new()
        .prefix("e0-kernel-")
        .tempdir_in(option_env!("E0_REPLAY_TMP").unwrap_or("/tmp"))?;
    let store = Store::create(tmp.path())?;
    store.write(|db| e0d::ensemble::init(db, &store.root))?;
    Ok((tmp, store))
}
fn send_text(s: &Store, text: &str) -> Result<Value> {
    let p = json!({"request_id":id("req"),"text":text,"media":[],"goal_id":""});
    s.write(|db| once(db, "message.send", &p, || ingress::send(db, &p)))
}
#[test]
fn handshake_and_single_writer() -> Result<()> {
    let (tmp, s) = setup()?;
    let owner = Owner::acquire(tmp.path())?;
    assert!(Owner::acquire(tmp.path()).is_err());
    let server = Server::bind(owner, &s)?;
    let info: Value = serde_json::from_slice(&fs::read(tmp.path().join("instance.json"))?)?;
    assert_eq!(
        tmp.path().join("e0.sock").metadata()?.permissions().mode() & 0o777,
        0o600
    );
    let stop = Arc::new(AtomicBool::new(false));
    let signal = stop.clone();
    let worker = thread::spawn(move || server.serve(signal, Arc::new(|_, p| Ok(p.clone()))));
    for k in ["directory", "dataset", "version", "instance", "build"] {
        let mut wrong = info.clone();
        wrong[k] = json!("不匹配");
        let mut stream = UnixStream::connect(tmp.path().join("e0.sock"))?;
        send(
            &mut stream,
            &json!({"id":1,"method":"hello","params":wrong}),
        )?;
        assert!(receive(&mut BufReader::new(stream))?.unwrap()["error"].is_string());
    }
    assert_eq!(request(tmp.path(), "ping", &json!({"n":9}))?["n"], 9);
    stop.store(true, Ordering::Release);
    worker.join().unwrap()?;
    assert!(!tmp.path().join("e0.sock").exists());
    let _released = Owner::acquire(tmp.path())?;
    assert_eq!(Store::create(tmp.path())?.dataset, s.dataset);
    Ok(())
}
#[test]
fn atomic_inbox_media_and_log() -> Result<()> {
    let (_tmp, s) = setup()?;
    let a=s.write(|db|ingress::stage(db,&json!({"type":"image/png","name":"图.png","data":"iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII="})))?;
    let p = json!({"request_id":"a","media":[a["id"]],"text":"消息","goal_id":""});
    let bad = json!({"request_id":"a","media":[a["id"],a["id"]]});
    assert!(
        s.write(|db| once(db, "message.send", &bad, || ingress::send(db, &bad)))
            .is_err()
    );
    let mut threads = Vec::new();
    for _ in 0..8 {
        let s = s.clone();
        let p = p.clone();
        threads.push(thread::spawn(move || {
            s.write(|db| once(db, "message.send", &p, || ingress::send(db, &p)))
        }));
    }
    let first = threads.pop().unwrap().join().unwrap()?;
    for h in threads {
        assert_eq!(h.join().unwrap()?, first);
    }
    assert!(
        s.write(|db| once(db, "message.send", &bad, || Ok(json!(null))))
            .is_err()
    );
    s.write(|db|{
        assert_eq!(one(db,"SELECT count(*) n FROM messages",[])?["n"],1);
        assert_eq!(one(db,"SELECT count(*) n FROM jobs",[])?["n"],1);
        assert_eq!(one(db,"SELECT message_id FROM media",[])?["message_id"],first["message_id"]);
        assert!(db.execute("UPDATE events SET data='2'",[]).is_err());
        assert!(db.execute("DELETE FROM events",[]).is_err());
        event(db,"correction",field(&first,"task_id"),"human",json!({"corrects":first["receipt"],"api_key":"no-secret","text":"Authorization: Bearer secret321"}))?;
        let log=query(db,"SELECT * FROM events ORDER BY seq",[])?;
        for pair in log.windows(2){assert_eq!(pair[0]["hash"],pair[1]["prev_hash"]);}
        let last=log.last().unwrap();assert_eq!(last["corrects"],first["receipt"]);
        assert!(!last.to_string().contains("secret"));
        Ok(())
    })?;
    assert!(clean(json!("长".repeat(30000)))["sha256"].is_string());
    Ok(())
}
#[test]
fn control_versions_and_downstream() -> Result<()> {
    let (_tmp, s) = setup()?;
    let shared = tempfile::tempdir()?;
    let dir = shared.path().canonicalize()?;
    let first = send_text(&s, "长期工作")?;
    let t = field(&first, "task_id");
    s.write(|db| {
        let key = control::create_goal(db, t, "co-1", "目标", "目标一")?;
        control::understand(db, t, "co-1", "第一版理解")?;
        let sub = child(db, t, "core", "re-1", "找依据")?;
        let grand = child(db, &sub, "core", "en-1", "实现")?;
        let change = |p| signed_change(db, &s.root, &p);
        change(json!({"id":key,"action":"goal","rev":1,"text":"新目标"}))?;
        assert!(change(json!({"id":key,"action":"pause","rev":1})).is_err());
        change(json!({"id":key,"action":"pause","rev":2}))?;
        change(json!({"id":key,"action":"resume","rev":3}))?;
        change(json!({"id":key,"action":"grant","rev":4,"grant":{"roots":[dir]}}))?;
        db.execute(
            "UPDATE jobs SET state='running' WHERE task_id=? AND state='queued'",
            [t],
        )?;
        change(json!({"id":key,"action":"grant","rev":5,"grant":{"roots":[]}}))?;
        assert_eq!(one(db, "SELECT rev FROM tasks WHERE id=?", [t])?["rev"], 3);
        assert_eq!(
            one(db, "SELECT count(*) n FROM jobs WHERE state='running'", [])?["n"],
            0
        );
        assert!(control::check_scope(&s.root, &json!({"roots":[s.root.parent()]})).is_err());
        change(json!({"id":t,"action":"stop","rev":3}))?;
        assert_eq!(
            one(db, "SELECT state FROM tasks WHERE id=?", [grand])?["state"],
            "stopped"
        );
        change(json!({"id":key,"action":"terminate","rev":6}))?;
        assert!(change(json!({"id":key,"action":"resume","rev":7})).is_err());
        assert!(control::reopen(db, t, "co-1", "失效版本").is_err());
        for state in ["terminated", "done"] {
            db.execute(
                "UPDATE goals SET state=? WHERE id=?",
                rusqlite::params![state, key],
            )?;
            assert!(
                e0d::ingress::send(
                    db,
                    &json!({"goal_id":key,"text":"不能继续修改已结束的目标"})
                )
                .is_err()
            );
            assert!(change(json!({"id":key,"action":"goal","rev":7,"text":"不应生效"})).is_err());
        }
        assert_eq!(
            query(db, "SELECT * FROM revisions WHERE kind='goal'", [])?.len(),
            2
        );
        Ok(())
    })
}
#[test]
fn timer_sleep_duplicate_and_explicit_memory() -> Result<()> {
    let (_tmp, s) = setup()?;
    let p = send_text(&s, "提醒")?;
    let t = field(&p, "task_id");
    s.write(|db| {
        follow::local(db, t, "记住：先说结论", &s.root)?;
        assert!(follow::local(db, t, "每 2 分钟提醒我核对", &s.root)?.is_some());
        follow::control(db, &json!({"action":"follow.pause","id":""}))?;
        let at = now() + 900_000;
        assert_eq!(follow::timers(db, at)?, 0);
        follow::control(db, &json!({"action":"follow.resume","id":""}))?;
        assert_eq!(follow::timers(db, at)?, 1);
        assert_eq!(follow::timers(db, at)?, 0);
        let next = one(db, "SELECT due_at FROM follows WHERE kind='reminder'", [])?;
        assert!(next["due_at"].as_i64().unwrap() > at);
        assert_eq!(
            one(
                db,
                "SELECT count(*) n FROM messages WHERE kind='reminder'",
                []
            )?["n"],
            1
        );
        Ok(())
    })
}
#[test]
fn watch_keeps_evidence_and_rejects_stale_results() -> Result<()> {
    let (_tmp, s) = setup()?;
    let file = tempfile::NamedTempFile::new()?;
    fs::write(file.path(), "初版")?;
    let p = send_text(&s, "关注计划")?;
    let key=s.write(|db|follow::create(db,field(&p,"task_id"),"co-1",&json!({"kind":"watch","text":"有什么变动","path":file.path().canonicalize()?,"approved":true})))?;
    follow::scan(&s)?;
    let get = || s.read(|db| one(db, "SELECT * FROM follows WHERE id=?", [&key]));
    let f = get()?;
    assert!(s.write(|db| follow::settle(db, field(&f, "pending")))?);
    follow::scan(&s)?;
    assert_eq!(get()?["pending"], "");
    fs::write(file.path(), "变动一")?;
    follow::scan(&s)?;
    let f = get()?;
    fs::write(file.path(), "变动二")?;
    assert!(!s.write(|db| follow::settle(db, field(&f, "pending")))?);
    assert_eq!(get()?["baseline"], "初版");
    follow::scan(&s)?;
    let f = get()?;
    s.write(|db| {
        follow::control(
            db,
            &json!({"action":"follow.revoke","id":key,"rev":f["rev"]}),
        )
    })?;
    assert!(!s.write(|db| follow::settle(db, field(&f, "pending")))?);
    assert_eq!(get()?["state"], "revoked");
    Ok(())
}

#[test]
fn restart_at_each_boundary_without_replay() -> Result<()> {
    use e0d::queue::*;
    let (tmp, s) = setup()?;
    let mut work = vec![];
    for n in 0..5 {
        let m = send_text(&s, &format!("请求{n}"))?;
        let task = field(&m, "task_id").to_owned();
        s.write(|db| {
            let job = one(db, "SELECT id FROM jobs WHERE task_id=?", [&task])?;
            let job = field(&job, "id");
            if n == 0 {
                return Ok(());
            }
            let claim = claim(db, job, false)?;
            let attempt = field(&claim, "attempt_id");
            if n >= 2 {
                begin(db, job, attempt)?;
                assert!(begin(db, job, attempt).is_err());
            }
            if n >= 3 {
                assert!(returned(db, job, attempt, "结果")?);
            }
            if n == 4 {
                message(db, &task, "co-1", "answer", "结果", json!({}))?;
                delivered(db, job, attempt)?;
            }
            Ok(())
        })?;
        work.push(task);
    }
    let reopened = Store::create(tmp.path())?;
    let pending = reopened.write(recover)?;
    assert_eq!(pending.len(), 1);
    assert_eq!(field(&pending[0], "task_id"), work[3]);
    reopened.write(|db| {
        let status = |t: &String| one(db, "SELECT state FROM jobs WHERE task_id=?", [t]);
        assert_eq!(status(&work[0])?["state"], "queued");
        assert_eq!(status(&work[1])?["state"], "queued");
        assert_eq!(status(&work[2])?["state"], "unknown");
        assert_eq!(status(&work[4])?["state"], "done");
        let j = &pending[0];
        control::stop(db, &work[3], "不再继续")?;
        assert!(!returned(
            db,
            field(j, "id"),
            field(j, "attempt_id"),
            "来迟的答复"
        )?);
        assert!(!delivered(db, field(j, "id"), field(j, "attempt_id"))?);
        assert_eq!(
            one(db, "SELECT count(*) n FROM messages WHERE role='core'", [])?["n"],
            1
        );
        Ok(())
    })?;
    assert!(reopened.write(recover)?.is_empty());
    Ok(())
}

#[test]
fn pause_preserves_pending_proposals_until_goal_or_grant_changes() -> Result<()> {
    let (_tmp, s) = setup()?;
    let r = send_text(&s, "长期工作")?;
    let task = field(&r, "task_id");
    let shared = tempfile::tempdir()?;
    let dir = shared.path().canonicalize()?;
    s.write(|db|{
        let goal=control::create_goal(db,task,"co-1","目标","目标")?;
        let change=|p|signed_change(db,&s.root,&p);
        let propose=||control::propose(db,task,"co-1",json!({"kind":"proposal","title":"写入共享目录","text":"同意写入","grant":{"roots":[&dir]}}));
        let first=propose()?;
        let other=propose()?;
        change(json!({"id":goal,"action":"pause","rev":1}))?;
        change(json!({"id":first,"action":"approve","rev":1}))?;
        assert_eq!(control::grants(db,&goal)?["roots"],json!([&dir]));
        assert_eq!(one(db,"SELECT state FROM goals WHERE id=?",[&goal])?["state"],"paused");
        let last=propose()?;
        change(json!({"id":goal,"action":"resume","rev":3}))?;
        assert!(change(json!({"id":other,"action":"approve","rev":1})).is_err());
        change(json!({"id":last,"action":"approve","rev":1}))?;
        Ok(())
    })
}

#[test]
fn an_unapproved_watch_only_inspects_the_file_name_and_metadata() -> Result<()> {
    let (_tmp, s) = setup()?;
    let file = tempfile::NamedTempFile::new()?;
    fs::write(file.path(), [0xff, 0x80])?;
    let p = send_text(&s, "关注该文件")?;
    let spec = json!({"kind":"watch","text":"检查指定变化","path":file.path().canonicalize()?});
    let request = s.write(|db| follow::create(db, field(&p, "task_id"), "co-1", &spec))?;
    let approve = || {
        s.write(|db| {
            approval::seed(db)?;
            let pending = control::apply(
                db,
                &s.root,
                &json!({"action":"approve","id":request,"rev":1}),
            )?;
            assert_eq!(pending["pending"], true);
            assert_eq!(one(db, "SELECT count(*) n FROM follows", [])?["n"], 0);
            e0d::approval::approve(db, &s.root, &approval::sign(db, &pending)?)
        })
    };
    assert!(approve().is_err());
    assert_eq!(
        s.read(|db| one(db, "SELECT count(*) n FROM follows", []))?["n"],
        0
    );
    fs::write(file.path(), "可读取的内容")?;
    approve()?;
    assert_eq!(
        s.read(|db| one(db, "SELECT count(*) n FROM follows", []))?["n"],
        1
    );
    Ok(())
}

#[test]
fn a_closed_editor_only_releases_its_own_unattached_media() -> Result<()> {
    let (_tmp, s) = setup()?;
    let stage = |window: &str| {
        s.write(|db| {
            ingress::stage(
                db,
                &json!({
                    "type":"audio/mp3","data":"SUQzAA==","name":"录音.mp3","window_id":window
                }),
            )
        })
    };
    let committed = stage("1")?;
    let draft = stage("1")?;
    let other = stage("2")?;
    let external = stage("")?;
    s.write(|db| ingress::send(db, &json!({"text":"保留","media":[committed["id"]]})))?;
    let read = |v: &Value| s.read(|db| ingress::media(db, field(v, "id")));
    assert_eq!(s.write(|db| ingress::release_uploads(db, Some("1")))?, 1);
    assert!(read(&draft).is_err());
    read(&other)?;
    assert_eq!(s.write(|db| ingress::release_uploads(db, None))?, 1);
    assert!(read(&other).is_err());
    assert_eq!(read(&committed)?["data"], "SUQzAA==");
    read(&external)?;
    assert_eq!(
        s.read(|db| one(db, "SELECT count(*) n FROM media_uploads", []))?["n"],
        0
    );
    Ok(())
}

#[test]
fn runtime_proposals_are_goal_bound_signed_and_can_be_revoked_directly() -> Result<()> {
    let (_tmp, s) = setup()?;
    let task = send_text(&s, "模拟器调试")?;
    let other = send_text(&s, "独立工作")?;
    let shared = tempfile::tempdir()?;
    let dir = shared.path().canonicalize()?;
    s.write(|db| {
        let task=field(&task,"task_id");
        let goal=control::create_goal(db,task,"co-1","调试","使用本机运行环境")?;
        let sibling=control::create_goal(db,field(&other,"task_id"),"co-1","另一目标","单独核对")?;
        let closed=json!({"docker":false,"ios_simulator":false});
        assert_eq!(control::grants(db,&goal)?["runtimes"],closed);
        let change=|id:&str,rev:i64,grant:Value|json!({"action":"grant","id":id,"rev":rev,"grant":grant});
        let ios=json!({"ios_simulator":true,"docker":false});
        assert!(control::apply(db,&s.root,&change("",1,json!({"roots":[],"runtimes":ios}))).is_err());
        assert!(control::apply(db,&s.root,&change(&goal,1,json!({"roots":[],"runtimes":{"docker":true}}))).is_err());
        signed_change(db,&s.root,&change(&goal,1,json!({"roots":[dir],"runtimes":ios})))?;
        let before=control::grants(db,&goal)?;
        let both=json!({"roots":[dir],"runtimes":{"ios_simulator":true,"docker":true}});
        let proposal=|grant:Value|json!({"kind":"proposal","title":"开启运行环境：Docker","text":"编译容器镜像","grant":grant});
        assert!(control::propose(db,task,"co-1",proposal(json!({"runtimes":both["runtimes"]}))).is_err());
        let decision=control::propose(db,task,"co-1",proposal(both.clone()))?;
        let card=parsed(field(&one(db,"SELECT card FROM decisions WHERE id=?",[&decision])?,"card"));
        assert_eq!(card["changes"],json!([{"label":"运行环境","before":"iOS 模拟器","after":"iOS 模拟器、Docker"}]));
        assert_eq!(card["grant"],both);
        let pending=control::apply(db,&s.root,&json!({"action":"approve","id":decision,"rev":1}))?;
        assert_eq!(pending["pending"],true);
        let approval=one(db,"SELECT reason,change FROM proposals WHERE id=?",[field(&pending,"id")])?;
        assert_eq!(approval["reason"],"开启运行环境：Docker");
        let diff=parsed(field(&approval,"change"));
        assert_eq!(diff["before"],before);
        assert_eq!(diff["after"],both);
        assert_eq!(control::grants(db,&goal)?,before);
        let signed=approval::sign(db,&pending)?;
        let mut changed=signed.clone();
        changed["digest"]=json!("其他授权");
        assert!(e0d::approval::approve(db,&s.root,&changed).is_err());
        assert_eq!(control::grants(db,&goal)?,before);
        e0d::approval::approve(db,&s.root,&signed)?;
        assert_eq!(control::grants(db,&goal)?,both);
        assert_eq!(control::grants(db,&sibling)?["runtimes"],closed);
        // 关闭也要检查整份授权。移除失效的目录和关闭 Docker 可一次完成。
        shared.close()?;
        assert!(control::apply(db,&s.root,&change(&goal,3,before)).is_err());
        assert_eq!(control::grants(db,&goal)?,both);
        let narrowed=json!({"roots":[],"runtimes":ios});
        let response=control::apply(db,&s.root,&change(&goal,3,narrowed.clone()))?;
        assert_ne!(response["pending"],true);
        assert_eq!(control::grants(db,&goal)?,narrowed);
        assert!(control::apply(db,&s.root,&change(&goal,4,both)).is_err());
        let response=control::apply(db,&s.root,&change(&goal,4,json!({"roots":[]})))?;
        assert_ne!(response["pending"],true);
        assert_eq!(e0d::native::Runtimes::read(&control::grants(db,&goal)?)?, Default::default());
        assert!(e0d::approval::approve(db,&s.root,&signed).is_err());
        Ok(())
    })?;
    let rows = e0d::observer::query(&s, &json!({"kind":"events"}))?;
    assert!(
        rows["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["kind"] == "goal.grant"
                && field(r, "summary").contains("运行环境 iOS 模拟器、Docker"))
    );
    Ok(())
}
