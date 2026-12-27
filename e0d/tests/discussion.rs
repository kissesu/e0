use anyhow::Result;
use e0d::{api, control, db::*, runtime::Runtime};
use serde_json::{Value, json};
use std::sync::Arc;

fn host() -> Result<(tempfile::TempDir, Arc<Runtime>, Value)> {
    let tmp = tempfile::Builder::new()
        .prefix("e0-discussion-")
        .tempdir()?;
    let rt = Runtime::new(Store::create(tmp.path())?, Default::default())?;
    let parent = api::handle(
        &rt,
        "message.send",
        &json!({
            "request_id":id("R"),"text":"核对交付记录","media":[]
        }),
    )?;
    let task = field(&parent, "task_id");
    let project = rt
        .store
        .write(|db| control::create_project(db, task, "co-1", "复跑记录", "保持原始次序"))?;
    let event=rt.store.write(|db|event(db,"receipt",task,"co-1",json!({
        "action_id":"A-本地","item":{"type":"commandExecution","command":"不可复制的命令","aggregatedOutput":"仅在原始回执可见"}
    })))?;
    let parts = json!({"project_id":project,"task_id":task,"event_id":event,"message_id":parent["message_id"]});
    Ok((tmp, rt, parts))
}

#[test]
fn discussion_preserves_order_and_versions_without_mutating_source() -> Result<()> {
    let (_tmp, rt, source) = host()?;
    let task = field(&source, "task_id");
    let project = field(&source, "project_id");
    let original = || {
        rt.store
            .read(|db| one(db, "SELECT * FROM tasks WHERE id=?", [task]))
    };
    let previous = original()?;
    let before = api::handle(&rt, "status", &json!({}))?;
    let references = json!([
        task,
        source["event_id"],
        "A-本地",
        task,
        "core",
        source["message_id"]
    ]);
    let location = api::handle(
        &rt,
        "view.read",
        &json!({"scope":"discussion","project_id":project,"references":references}),
    )?;
    assert_eq!(before, api::handle(&rt, "status", &json!({}))?);
    assert_eq!(
        location["references"],
        json!([
            task,
            source["event_id"],
            "A-本地",
            "core",
            source["message_id"]
        ])
    );
    let mut msg = json!({"project_id":project,"text":"想再讨论判断依据","references":location["references"],
        "media":[],"request_id":id("R")});
    let receipt = api::handle(&rt, "message.send", &msg)?;
    assert_ne!(receipt["task_id"], source["task_id"]);
    assert_eq!(previous, original()?);
    assert_eq!(receipt, api::handle(&rt, "message.send", &msg)?);
    msg["references"] = json!([]);
    assert!(api::handle(&rt, "message.send", &msg).is_err());
    let snapshot = api::handle(
        &rt,
        "view.read",
        &json!({"project_id":project,"query":"A-本地"}),
    )?;
    assert_eq!(snapshot["messages"][0]["id"], receipt["message_id"]);
    assert_eq!(
        snapshot["messages"][0]["references"],
        location["references"]
    );
    let saved = rt.store.read(|db| {
        query(
            db,
            "SELECT kind,details FROM message_links WHERE message_id=? ORDER BY position",
            [field(&receipt, "message_id")],
        )
    })?;
    assert_eq!(saved.len(), 5);
    assert_eq!(saved[0]["kind"], "任务");
    assert_eq!(parsed(field(&saved[0], "details"))["修订"], previous["rev"]);
    assert!(!json!(saved).to_string().contains("不可复制的命令"));
    assert!(!json!(saved).to_string().contains("仅在原始回执可见"));
    Ok(())
}

#[test]
fn reject_foreign_and_unresolved_refs_before_issuing_work() -> Result<()> {
    let (_tmp, rt, source) = host()?;
    let before = api::handle(&rt, "status", &json!({}))?;
    for (project, refs) in [
        ("", json!([source["task_id"]])),
        ("", json!(["A-本地"])),
        (
            field(&source, "project_id"),
            json!([source["event_id"], "N-仅供监控"]),
        ),
        (
            field(&source, "project_id"),
            json!([{"id":"core","note":"不能把标注夹进对话"}]),
        ),
        ("", json!("core")),
        ("", json!([""])),
    ] {
        let msg = json!({"project_id":project,"text":"讨论","request_id":id("R"),"references":refs,"scope":"discussion"});
        assert!(api::handle(&rt, "view.read", &msg).is_err());
        assert!(api::handle(&rt, "message.send", &msg).is_err());
    }
    assert_eq!(before, api::handle(&rt, "status", &json!({}))?);
    rt.store.read(|db| {
        assert_eq!(one(db, "SELECT count(*) n FROM messages", [])?["n"], 1);
        assert_eq!(one(db, "SELECT count(*) n FROM message_links", [])?["n"], 0);
        Ok(())
    })
}
