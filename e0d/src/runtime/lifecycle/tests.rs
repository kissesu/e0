//! 一次真实的宿主任务，领取和回执边界直接走队列。这里不启动订阅客户端。
use super::*;
use crate::{api, ingress, observer};
use rusqlite::Connection;
use std::os::unix::fs::PermissionsExt;

struct Lab {
    _dir: tempfile::TempDir,
    host: Arc<Runtime>,
    goal: String,
    core: Value,
}
fn start(store: &Store, group: &str, kind: &str) -> Result<Value> {
    store.write(|db| {
        let row = one(
            db,
            "SELECT j.id,j.task_id,m.role,p.state goal_state FROM jobs j JOIN tasks t ON t.id=j.task_id
            JOIN members m ON m.id=j.member_id LEFT JOIN goals p ON p.id=t.goal_id
            WHERE t.group_id=? AND j.kind=? AND j.state='queued' ORDER BY j.rowid LIMIT 1",
            params![group, kind],
        )?;
        let job = field(&row, "id");
        ensemble::capture(db, &store.root, field(&row, "task_id"))?;
        let mut turn = queue::claim(db, job, false)?;
        bind_workspace(db, &mut turn, &row)?;
        turn["context"] = ensemble::context(db, job)?.into();
        queue::begin(db, job, field(&turn, "attempt_id"))?;
        Ok(turn)
    })
}
fn finish(db: &Connection, turn: &Value) -> Result<()> {
    let job = field(turn, "job_id");
    let attempt = field(turn, "attempt_id");
    assert!(queue::returned(db, job, attempt, "核对完毕")?);
    assert!(queue::delivered(db, job, attempt)?);
    Ok(())
}
impl Lab {
    fn new() -> Result<Self> {
        let dir = tempfile::Builder::new()
            .prefix("e0-group-runtime-")
            .tempdir()?;
        let host = Runtime::new(Store::create(dir.path())?, PathBuf::new())?;
        let init = host
            .store
            .write(|db| ingress::send(db, &json!({"text":"原私人文字，不能复制到测试群"})))?;
        let core = start(&host.store, "core", "human")?;
        let goal = host.store.write(|db| {
            control::create_goal(db, field(&init, "task_id"), "co-1", "改版验收", "复跑附件")
        })?;
        Ok(Self {
            _dir: dir,
            host,
            goal,
            core,
        })
    }
    fn call(&self, actor: &Value, tool: &str, params: Value) -> Result<Value> {
        ensemble::prepare_call(
            &self.host.store,
            field(actor, "job_id"),
            &id("op"),
            tool,
            &params,
        )?
        .run()
    }
    fn plan(&self, items: &[&str]) -> Result<Vec<Value>> {
        let plan = self.call(
            &self.core,
            "e0_work_start",
            json!({"project":"资料","items":items}),
        )?;
        Ok(plan["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["item_id"].clone())
            .collect())
    }
    fn setup(&self) -> Result<String> {
        let items = self.plan(&["核对材料"])?;
        self.temporary(&items[0])
    }
    fn temporary(&self, item: &Value) -> Result<String> {
        let result=self.call(&self.core,"e0_group_create",json!({"item_id":item,"name":"核对群","mission":"复跑交接内容","work_scope":"当前目标","reason":"独立检查","temporary":true,"exit_when":"交回结果"}))?;
        let group = field(&result, "id");
        let row = self.lifecycle(group)?;
        assert_eq!(row["stage"], "preparing");
        assert!(self.host.prepare_group(&row)?);
        assert_eq!(self.lifecycle(group)?["stage"], "ready");
        Ok(group.into())
    }
    fn lifecycle(&self, id: &str) -> Result<Value> {
        self.host.store.read(|db|one(db,"SELECT l.*,g.goal_id FROM group_lifecycle l JOIN groups g ON g.id=l.group_id WHERE group_id=?",[id]))
    }
    fn post(&self, group: &str, rx: &str, artifact: &str) -> Result<Value> {
        let mut p = json!({"type":"work","text":rx,"groups":[group]});
        if !artifact.is_empty() {
            p["refs"] = json!([{"kind":"artifact","id":artifact}])
        }
        self.call(&self.core, "e0_board_post", p)
    }
    fn artifact(&self, t: &Value) -> Result<String> {
        let root = &self.host.store.root;
        let task = self
            .host
            .store
            .read(|db| one(db, "SELECT * FROM tasks WHERE id=?", [field(t, "id")]))?;
        fs::write(
            environment::candidate(root, &task).join("核对.txt"),
            "可核对的原件",
        )?;
        self.host
            .store
            .write(|db| environment::artifact(db, root, field(t, "job_id"), "核对.txt", "验收材料"))
    }
    fn view(&self, mut p: Value) -> Result<Value> {
        p["goal_id"] = json!(self.goal);
        observer::query(&self.host.store, &p)
    }
}

#[test]
fn system_dialog_explanation_precedes_the_action_and_asks_when_away() -> Result<()> {
    let lab = Lab::new()?;
    let rule = field(&lab.core, "context");
    for word in [
        "共同规范",
        "管理员密码",
        "系统 Touch ID",
        "隐私权限",
        "钥匙串",
        "取消",
        "答复同意",
    ] {
        assert!(rule.contains(word), "缺少 {word}");
    }
    let host = &lab.host;
    let explain = |id: &str| {
        let args = json!({"kind":"system","title":"查看文件夹","text":"系统会询问文件夹访问权限。核对清单只读取文件，点允许继续，取消就跳过。"});
        ensemble::prepare_call(
            &host.store,
            field(&lab.core, "job_id"),
            id,
            "e0_human_request",
            &args,
        )?
        .write(|_| Ok(()), |_, _| Ok(()), || !host.phone.away_from_mac())
    };
    let pulse = |away| api::handle(host, "notices.pending", &json!({"away":away,"pulse":true}));
    assert!(host.phone.away_from_mac());
    pulse(false)?;
    let present = explain("present")?;
    assert_eq!(present["wait_for_reply"], false);
    let view = host.store.read(|db| crate::view::read(db, &json!({})))?;
    assert!(
        view["messages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["id"] == present["id"]
                && m["kind"] == "system"
                && field(m, "text").contains("只读取"))
    );
    assert_eq!(view["decisions"], json!([]));
    pulse(true)?;
    let away = explain("away")?;
    assert_eq!(away["wait_for_reply"], true);
    let pending = api::handle(host, "notices.pending", &json!({"away":true}))?;
    assert_eq!(pending[0]["kind"], "decision");
    pulse(false)?;
    assert_eq!(explain("away")?, away);
    let view = host.store.read(|db| crate::view::read(db, &json!({})))?;
    assert_eq!(view["decisions"][0]["id"], away["id"]);
    assert_eq!(view["decisions"][0]["kind"], "question");
    assert_eq!(view["decisions"].as_array().unwrap().len(), 1);
    Ok(())
}

fn direct_goal() -> Result<Lab> {
    let dir = tempfile::tempdir()?;
    let host = Runtime::new(Store::create(dir.path())?, PathBuf::new())?;
    let sent = host
        .store
        .write(|db| ingress::send(db, &json!({"text":"核对催款清单","new_goal":{}})))?;
    let core = start(&host.store, "core", "human")?;
    Ok(Lab {
        _dir: dir,
        host,
        goal: field(&sent, "goal_id").into(),
        core,
    })
}

fn publish_twice(lab: &Lab, turn: &Value, text: &str) -> Result<()> {
    let job = field(turn, "job_id");
    let attempt = field(turn, "attempt_id");
    assert!(
        lab.host
            .store
            .write(|db| queue::returned(db, job, attempt, text))?
    );
    lab.host.publish(job, attempt, text)?;
    lab.host.publish(job, attempt, text)
}

fn complete_understanding(lab: &Lab, repair: &Value) -> Result<()> {
    lab.call(repair,"e0_goal_understanding",json!({
        "text":"核对清单","facts":"收到清单","hypotheses":"暂无","questions":"暂无","name":"催款清单"
    }))?;
    publish_twice(lab, repair, "已补交理解。")
}

#[test]
fn direct_goal_repair_delivers_the_original_answer_once_even_after_pause() -> Result<()> {
    for pause in [false, true] {
        let lab = direct_goal()?;
        let answer = "首轮核对结果是第十项缺少日期，其他条目齐全。";
        publish_twice(&lab, &lab.core, answer)?;
        let answers = || {
            lab.host.store.read(|db| {
                query(
                    db,
                    "SELECT text FROM messages WHERE goal_id=? AND kind='answer'",
                    [&lab.goal],
                )
            })
        };
        assert!(answers()?.is_empty());
        let mut repair = start(&lab.host.store, "core", "goal_understanding")?;
        if pause {
            let change = |action: &str, rev: i64| {
                lab.host.store.write(|db| {
                    control::apply(
                        db,
                        &lab.host.store.root,
                        &json!({"action":action,"id":lab.goal,"rev":rev}),
                    )
                })
            };
            change("pause", 1)?;
            publish_twice(&lab, &repair, "暂停期间未补交。")?;
            assert!(answers()?.is_empty());
            change("resume", 2)?;
            repair = start(&lab.host.store, "core", "goal_understanding")?;
        }
        complete_understanding(&lab, &repair)?;
        assert_eq!(answers()?, vec![json!({"text":answer})]);
        let original = lab.host.store.read(|db| {
            one(
                db,
                "SELECT result FROM jobs WHERE id=?",
                [field(&repair, "job_id")],
            )
        })?;
        assert_eq!(original["result"], "已补交理解。");
    }
    Ok(())
}

#[test]
fn direct_goal_repair_respects_delegation_review_and_human_decisions() -> Result<()> {
    for (tool, args) in [
        ("e0_task_delegate", json!({"member":"re-1","text":"请核对"})),
        ("e0_check_request", json!({"text":"请检查"})),
        ("e0_verify_request", json!({"text":"独立复核清单"})),
        (
            "e0_human_request",
            json!({"kind":"question","title":"核对范围","text":"是否继续？","options":["是","否"]}),
        ),
    ] {
        let lab = direct_goal()?;
        let mut args = args;
        if tool == "e0_task_delegate" {
            args["item_id"] = lab.plan(&["核对"])?[0].clone();
        }
        lab.call(&lab.core, tool, args)?;
        publish_twice(&lab, &lab.core, "等待其他人核对，尚不能作为结论。")?;
        let repair = start(&lab.host.store, "core", "goal_understanding")?;
        complete_understanding(&lab, &repair)?;
        let answers = lab.host.store.read(|db| {
            query(
                db,
                "SELECT text FROM messages WHERE goal_id=? AND kind='answer'",
                [&lab.goal],
            )
        })?;
        assert!(answers.is_empty(), "{tool} 不应对人发布 {answers:?}");
    }
    Ok(())
}

#[test]
fn direct_goal_repair_failure_never_delivers_unconfirmed_answers() -> Result<()> {
    let lab = direct_goal()?;
    publish_twice(&lab, &lab.core, "首轮暂定结论。")?;
    let repair = start(&lab.host.store, "core", "goal_understanding")?;
    publish_twice(&lab, &repair, "仍未补交理解。")?;
    let rows = lab.host.store.read(|db| {
        query(
            db,
            "SELECT kind FROM messages WHERE goal_id=? AND kind IN ('answer','failure')",
            [&lab.goal],
        )
    })?;
    assert_eq!(rows, vec![json!({"kind":"failure"})]);
    Ok(())
}

#[test]
fn board_and_links_do_not_read_on_behalf_of_members() -> Result<()> {
    let lab = Lab::new()?;
    let group = lab.setup()?;
    let group_view = lab.view(json!({"kind":"group","group_id":group}))?;
    assert_eq!(group_view["group"]["members"].as_array().unwrap().len(), 7);
    assert_eq!(group_view["creator"], "core");
    assert!(
        group_view["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["kind"] == "group.created")
    );
    assert!(
        lab.view(json!({"kind":"network"}))?["edges"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let text = "仅交接两条复现步骤";
    let post = lab.post(&group, text, "")?;
    let event = field(&post, "id");
    let direct = lab.call(
        &lab.core,
        "e0_group_message",
        json!({"group":group,"text":"按第一次回复核对"}),
    )?;
    let edge = lab.view(json!({"kind":"edge","source":"core","target":group}))?;
    assert_eq!(edge["total"], 2);
    let messages = edge["messages"].as_array().unwrap();
    assert!(messages.iter().any(|message| message["text"] == text));
    assert!(
        messages
            .iter()
            .any(|message| message["text"] == "按第一次回复核对")
    );
    let q = json!({"kind":"board","post_id":event});
    let initial = lab.view(q.clone())?;
    assert_eq!(initial["post"]["text"], text);
    assert_eq!(initial["post"]["status"], "待接手");
    assert_eq!(initial["post"]["read_count"], 0);
    let list = lab.view(json!({"kind":"board","query":"复现步骤","limit":1}))?;
    assert_eq!(list["total"], 1);
    for term in ["按第一次回复核对", "仅交接两条复现步骤"] {
        let found = lab.view(json!({"kind":"events","query":term}))?;
        assert!(found["total"].as_i64().unwrap() > 0, "未检索到原消息");
    }
    assert_eq!(list["cursor"], initial["cursor"]);
    assert_eq!(lab.view(q.clone())?["cursor"], initial["cursor"]);
    assert!(
        observer::query(
            &lab.host.store,
            &json!({"kind":"board","goal_id":"缺失","post_id":event})
        )
        .is_err()
    );
    let job = start(&lab.host.store, &group, "board")?;
    assert_eq!(job["source"], "");
    assert!(!field(&job, "context").contains("原私人文字"));
    assert!(field(&job, "context").contains("非核心群沿原委派交核心群转达"));
    assert!(
        lab.call(
            &job,
            "e0_human_request",
            json!({"kind":"system","title":"系统授权","text":"不能直接发送"})
        )
        .is_err()
    );
    lab.call(&job, "e0_board_read", json!({"post":event}))?;
    lab.call(
        &job,
        "e0_task_claim",
        json!({"public_task":post["public_task"],"rev":post["rev"]}),
    )?;
    let detail = lab.view(q)?;
    assert_eq!(detail["post"]["status"], "已接手");
    assert_eq!(detail["claims"].as_array().unwrap().len(), 1);
    assert_eq!(detail["reads"].as_array().unwrap().len(), 1);
    assert!(detail["cursor"].as_i64() > initial["cursor"].as_i64());
    let target = api::handle(
        &lab.host,
        "view.read",
        &json!({"scope":"discussion","goal_id":lab.goal,"references":[event,direct["id"]]}),
    )?;
    assert_eq!(target["references"], json!([event, direct["id"]]));
    Ok(())
}

#[test]
fn delegated_receipt_and_public_attempt_read_only_the_exact_artifact() -> Result<()> {
    let lab = Lab::new()?;
    let group = lab.setup()?;
    let root = &lab.host.store.root;
    let asset = lab.artifact(&lab.core)?;
    let posted = lab.post(&group, "按附件读取", &asset)?;
    let notification = start(&lab.host.store, &group, "board")?;
    let mut mounts = vec![];
    assert!(materials(&lab.host.store, &notification, &mut mounts)?.is_empty());
    lab.call(
        &notification,
        "e0_task_claim",
        json!({"public_task":posted["public_task"],"rev":posted["rev"]}),
    )?;
    lab.host.store.write(|db| finish(db, &notification))?;
    let attempt = start(&lab.host.store, &group, "board_claim")?;
    let list = materials(&lab.host.store, &attempt, &mut mounts)?;
    assert_eq!(list.len(), 1);
    let path = root.join("artifacts").join(&asset);
    assert_eq!(mounts, vec![path.clone()]);
    assert_eq!(list[0]["id"], asset);
    fs::write(path.join("核对.txt"), "另一个版本")?;
    assert!(materials(&lab.host.store, &attempt, &mut vec![]).is_err());
    Ok(())
}

#[test]
fn release_restarts_after_partial_deletion_without_losing_the_tool() -> Result<()> {
    let mut lab = Lab::new()?;
    let group = lab.setup()?;
    let root = lab.host.store.root.clone();
    lab.call(
        &lab.core,
        "e0_group_message",
        json!({"group":group,"text":"保留本轮核对工具"}),
    )?;
    let job = start(&lab.host.store, &group, "group_message")?;
    let artifact = lab.artifact(&job)?;
    let state = lab.host.store.write(|db| {
        finish(db, &job)?;
        one(
            db,
            "SELECT id,group_id,worktree,state,rev FROM tasks WHERE id=?",
            [field(&job, "id")],
        )
    })?;
    environment::cleanup(&lab.host.store, &state)?;
    let owner = work(&root, "core");
    let received = owner.join("tools").join(&artifact).join("核对.txt");
    let stable = root.join("artifacts").join(&artifact).join("核对.txt");
    let external = owner.join("属于接收群的文件.txt");
    fs::write(&external, "仍需保留")?;
    let member = required(&job, "worker")?;
    let notes = root.join("notes").join(&group).join(member);
    fs::create_dir_all(&notes)?;
    std::os::unix::fs::symlink(&external, notes.join("对外部的引用"))?;
    fs::write(notes.join("笔记.md"), "仅本次保留")?;
    lab.call(
        &lab.core,
        "e0_group_release",
        json!({"group":group,"reason":"核对结束","tools":[artifact]}),
    )?;
    lab.host.store.write(ensemble::settle)?;
    let row = lab.lifecycle(&group)?;
    assert_eq!(row["stage"], "releasing");
    let workspace = root.join("work");
    let prior = workspace.metadata()?.permissions();
    fs::set_permissions(&workspace, fs::Permissions::from_mode(0o500))?;
    let first = lab.host.release_group(&row);
    fs::set_permissions(&workspace, prior)?;
    assert!(first.is_err());
    assert!(work(&root, &group).is_dir());
    assert!(!notes.exists());
    assert_eq!(lab.lifecycle(&group)?["stage"], "releasing");
    assert_eq!(
        environment::digest(&received)?,
        environment::digest(&stable)?
    );
    lab.host = Runtime::new(Store::create(&root)?, PathBuf::new())?;
    assert!(lab.host.release_group(&lab.lifecycle(&group)?)?);
    assert_eq!(lab.lifecycle(&group)?["stage"], "released");
    for d in ["work", "notes", "groups", "native/codex", "native/claude"] {
        assert!(!root.join(d).join(&group).exists());
    }
    assert_eq!(fs::read_to_string(&external)?, "仍需保留");
    assert_eq!(fs::read_to_string(&received)?, "可核对的原件");
    let inbox = json!({"goal_id":lab.goal,"group_id":"core","worker":"co-1","job_id":"test-job"});
    let retained = materials(&lab.host.store, &inbox, &mut vec![])?;
    assert_eq!(retained.len(), 1);
    assert_eq!(retained[0]["id"], artifact);
    for (key, value) in [
        ("goal_id", "other"),
        ("worker", "en-1"),
        ("group_id", "other"),
    ] {
        let mut other = inbox.clone();
        other[key] = json!(value);
        assert!(materials(&lab.host.store, &other, &mut vec![])?.is_empty());
    }
    assert_eq!(
        environment::digest(&received)?,
        environment::digest(&stable)?
    );
    let checks = lab.host.store.read(|db| {
        one(
            db,
            "SELECT count(*) FILTER(WHERE kind='group.cleanup_started') started,
        count(*) FILTER(WHERE kind='member.cleaned') members,
        count(*) FILTER(WHERE kind='group.released' AND json_extract(data,'$.verified')=1
          AND json_extract(data,'$.bytes')>0) released FROM events WHERE group_id=?",
            [&group],
        )
    })?;
    assert_eq!(checks, json!({"started":1,"members":7,"released":1}));
    Ok(())
}

#[test]
fn narrowing_a_goal_invalidates_only_jobs_exceeding_the_new_scope() -> Result<()> {
    let lab = Lab::new()?;
    let store = &lab.host.store;
    let shared = tempfile::tempdir()?;
    let dir = shared.path().canonicalize()?;
    let grant = |rev, roots: Value| {
        store.write(|db| {
            let p = control::apply(
                db,
                &store.root,
                &json!({"id":lab.goal,"rev":rev,"action":"grant","grant":{"roots":roots}}),
            )?;
            crate::approval::tests::sign_for_test(db, &store.root, &p)
        })
    };
    grant(1, json!([dir]))?;
    let items = lab.plan(&["只读原文", "核对目录"])?;
    let local =lab.call(&lab.core,"e0_group_create",json!({"item_id":items[0],"name":"只读原文","mission":"只核对材料","exit_when":"给出结论","work_scope":"当前目标","reason":"不需要目录","scope":{"roots":[]}}))?;
    let local = required(&local, "id")?.to_owned();
    lab.host.prepare_group(&lab.lifecycle(&local)?)?;
    let shared_group =lab.call(&lab.core,"e0_group_create",json!({"item_id":items[1],"name":"核对目录","mission":"在共享目录核对","exit_when":"给出实测结果","work_scope":"当前目标","reason":"需要目录"}))?;
    let shared_group = required(&shared_group, "id")?;
    lab.host.prepare_group(&lab.lifecycle(shared_group)?)?;
    let take = |group: &str, item: &Value| -> Result<Value> {
        let request = lab.call(
            &lab.core,
            "e0_task_delegate",
            json!({"group":group,"item_id":item,"rev":1,"text":"各自核对材料"}),
        )?;
        let turn = start(store, group, "group_delegate")?;
        lab.call(
            &turn,
            "e0_task_claim",
            json!({"delegation":request["id"],"rev":request["rev"]}),
        )?;
        Ok(turn)
    };
    let narrow = take(&local, &items[0])?;
    let wide = take(shared_group, &items[1])?;
    assert_eq!(parsed(field(&narrow, "grants"))["roots"], json!([]));
    assert_eq!(parsed(field(&wide, "grants"))["roots"], json!([dir]));
    grant(2, json!([]))?;
    store.write(|db| {
        for (j, expected) in [(&narrow, "running"), (&wide, "stopped")] {
            let job = field(j, "job_id");
            assert_eq!(
                one(db, "SELECT state FROM jobs WHERE id=?", [job])?["state"],
                expected
            );
        }
        finish(db, &narrow)?;
        assert!(!queue::returned(
            db,
            field(&wide, "job_id"),
            field(&wide, "attempt_id"),
            "过期工作"
        )?);
        Ok(())
    })?;
    let next = start(store, shared_group, "reconsider")?;
    assert_eq!(next["id"], wide["id"]);
    assert!(field(&next, "context").contains("各自核对材料"));
    assert_eq!(parsed(field(&next, "grants"))["roots"], json!([]));
    assert_ne!(next["attempt_id"], wide["attempt_id"]);
    Ok(())
}

#[test]
fn human_discussion_starts_with_core_and_cannot_replace_an_internal_task() -> Result<()> {
    let lab = Lab::new()?;
    let g = lab.setup()?;
    let post = lab.post(&g, "只在可见群内处理的工作", "")?;
    let request = start(&lab.host.store, &g, "board")?;
    lab.call(
        &request,
        "e0_group_message",
        json!({"group":"core","text":"请核对已知条件"}),
    )?;
    lab.host.store.write(|db| finish(db, &request))?;
    let back = start(&lab.host.store, "core", "group_message")?;
    let refs = json!([request["id"], post["public_task"], back["id"]]);
    let ui = lab
        .host
        .store
        .read(|db| crate::view::read(db, &json!({"goal_id":lab.goal})))?;
    let tasks = ui["tasks"].as_array().unwrap();
    assert!(tasks.iter().any(|row| row["id"] == lab.core["id"]));
    for target in refs.as_array().unwrap() {
        assert!(!tasks.iter().any(|row| row["id"] == *target));
        let bad = json!({"task_id":target,"goal_id":lab.goal,"text":"仅供核心群判断"});
        assert!(lab.host.store.write(|db| ingress::send(db, &bad)).is_err());
    }
    let accepted = lab.host.store.write(|db| {
        ingress::send(
            db,
            &json!({"goal_id":lab.goal,"text":"一起讨论","references":refs}),
        )
    })?;
    let target = field(&accepted, "task_id");
    lab.host.store.read(|db| {
        let item = one(
            db,
            "SELECT group_id,member_id,origin FROM tasks WHERE id=?",
            [target],
        )?;
        assert_eq!(
            item,
            json!({"group_id":"core","member_id":"co-1","origin":"human"})
        );
        let links = crate::references::context(db, field(&accepted, "message_id"))?;
        assert_eq!(links.len(), 3);
        assert!(!json!(links).to_string().contains("只在可见群内处理"));
        assert!(queue::current(
            db,
            field(&back, "job_id"),
            field(&back, "attempt_id")
        )?);
        assert_eq!(
            one(
                db,
                "SELECT count(*) n FROM messages WHERE text='仅供核心群判断'",
                []
            )?["n"],
            0
        );
        Ok(())
    })
}

#[test]
fn unclaimed_work_is_not_reported_as_a_resource_shortage() -> Result<()> {
    let lab = Lab::new()?;
    let team = lab.setup()?;
    let request = lab.call(
        &lab.core,
        "e0_group_message",
        json!({"group":team,"text":"请提出需要复核的事"}),
    )?;
    let job = start(&lab.host.store, &team, "group_message")?;
    let post = lab.call(
        &job,
        "e0_board_post",
        json!({"type":"work","text":"缺口判断的复测"}),
    )?;
    let task = post["public_task"].clone();
    assert!(request["id"].is_string() && task.is_string());
    lab.host.store.write(|db| {
        finish(db, &job)?;
        finish(db, &lab.core)?;
        Ok(())
    })?;
    let ui = lab
        .host
        .store
        .read(|db| crate::view::read(db, &json!({"goal_id":lab.goal})))?;
    assert!(ui["goals"][0]["waiting_since"].is_null());
    assert_eq!(ui["goals"][0]["status"], "推进中");
    let network = lab.view(json!({"kind":"network"}))?;
    assert_eq!(network["goals"][0]["status"], "推进中");
    let query = json!({"kind":"tasks","task_id":task});
    assert_eq!(lab.view(query.clone())?["tasks"][0]["status"], "待接手");
    let wake = start(&lab.host.store, "core", "board")?;
    lab.call(
        &wake,
        "e0_task_claim",
        json!({"public_task":task,"rev":post["rev"]}),
    )?;
    assert_eq!(lab.view(query)?["tasks"][0]["status"], "已接手");
    Ok(())
}

#[test]
fn desktop_feed_pairs_receipts_and_keeps_each_public_message() -> Result<()> {
    let lab = Lab::new()?;
    let read = || {
        lab.host.store.read(|db| {
            let view = crate::view::read(db, &json!({}))?;
            Ok(view["collaboration"]["feed"].as_array().unwrap().clone())
        })
    };
    let send = |body| lab.host.record(&lab.core, &[], body);
    assert!(
        read()?
            .iter()
            .any(|s| s["member_id"] == "co-1" && s["finished_at"].is_null())
    );
    let command = json!({"type":"commandExecution","command":"printf 20","status":"inProgress",
        "cwd":"/tmp/private","arguments":{"private":"不应公开"}});
    send(json!({"kind":"receipt","action":"cmd-1","stage":"started","item":command}))?;
    send(json!({"kind":"command.output","action":"cmd-1","line":"三","tail":"一\n二\n三"}))?;
    let first = read()?;
    let run = first.iter().find(|s| s["tone"] == "run").unwrap();
    assert!(run["finished_at"].is_null());
    assert!(run["result"].is_null());
    assert_eq!(run["output"], "一\n二\n三");
    assert!(!run.to_string().contains("private"));
    send(
        json!({"kind":"receipt","action":"cmd-1","stage":"completed","item":{
        "type":"commandExecution","command":"printf 20","exitCode":0,
        "aggregatedOutput":"跳过这一行\n1\n2\n3\n4\n5\npassword=secret_value"}}),
    )?;
    send(
        json!({"kind":"receipt","action":"cmd-2","stage":"completed","item":{
        "type":"commandExecution","command":"printf 21","exitCode":1}}),
    )?;
    lab.host.store.write(|db| {
        for text in ["交回核对意见", "[复核] 已补充命令输出"] {
            crate::db::event(
                db,
                "group.message",
                field(&lab.core, "task_id"),
                "co-1",
                json!({"from_group":"core","to_group":"problems","text":text}),
            )?;
        }
        crate::db::event(
            db,
            "receipt",
            field(&lab.core, "task_id"),
            "co-1",
            json!({"late":true,"item":{"type":"commandExecution","command":"迟到"}}),
        )?;
        Ok(())
    })?;
    let next = read()?;
    let tools = next
        .iter()
        .filter(|s| s["tone"] == "run")
        .collect::<Vec<_>>();
    assert_eq!(tools.len(), 2);
    assert_eq!(tools[1]["id"], run["id"]);
    assert!(tools[1]["finished_at"].is_number());
    assert_eq!(tools[1]["result"], "已完成");
    assert_eq!(tools[0]["result"], "失败 · 退出码 1");
    assert_eq!(tools[1]["output"], "1\n2\n3\n4\n5\n[已脱敏]");
    assert_eq!(tools[0]["text"], "未能完成运行 printf 21");
    assert_eq!(
        next.iter()
            .filter(|s| s["tone"] == "say" && s["target"] == "problems")
            .count(),
        2
    );
    assert!(next.iter().any(|s| s["text"] == "[复核] 已补充命令输出"));
    assert!(
        !next
            .iter()
            .any(|s| s["member_id"] == "co-1" && s["finished_at"].is_null())
    );
    Ok(())
}

#[test]
fn an_unavailable_ability_index_never_discards_native_receipts() -> Result<()> {
    let lab = Lab::new()?;
    lab.host.store.write(|db| {
        db.execute_batch("ALTER TABLE ability_calls RENAME TO temporarily_unavailable")?;
        Ok(())
    })?;
    lab.host.record(&lab.core, &[], json!({
        "kind":"receipt","action_id":"cmd-1","stage":"completed",
        "item":{"type":"commandExecution","command":"printf 20","exitCode":0,"aggregatedOutput":"20"}
    }))?;
    lab.host.store.read(|db| {
        let proof = one(db, "SELECT e.id, json_extract(e.data,'$.item.aggregatedOutput') output,
             json_extract(n.data,'$.receipt_id') retained
          FROM events e JOIN events n ON n.task_id=e.task_id AND n.attempt_id=e.attempt_id AND n.seq>e.seq
          WHERE e.kind='receipt' AND e.action_id='cmd-1' AND n.kind='capability.unconfirmed'", [])?;
        assert_eq!(proof["output"], "20");
        assert_eq!(proof["retained"], proof["id"]);
        Ok(())
    })
}

#[test]
fn disabled_assignee_and_checker_do_not_strand_the_group() -> Result<()> {
    let lab = Lab::new()?;
    let items = lab.plan(&["检查交付", "先核对", "再核对"])?;
    let group = lab.temporary(&items[0])?;
    let store = &lab.host.store;
    let offer = lab.call(
        &lab.core,
        "e0_task_delegate",
        json!({"item_id":items[0],"group":group,"rev":1,"text":"独立核对"}),
    )?;
    let sender = start(store, &group, "group_delegate")?;
    lab.call(
        &sender,
        "e0_task_claim",
        json!({"delegation":offer["id"],"rev":offer["rev"]}),
    )?;
    let member = format!("{group}-re-1");
    let delegate = |item: &Value| {
        lab.call(
            &sender,
            "e0_task_delegate",
            json!({"item_id":item,"member":member,"text":"检查交付条件"}),
        )
    };
    delegate(&items[1])?;
    let current = start(store, &group, "delegate")?;
    lab.call(&current, "e0_check_request", json!({"text":"复核原件"}))?;
    store.write(|db| finish(db, &current))?;
    delegate(&items[2])?;
    let change = |state: &str| {
        lab.call(
            &sender,
            "e0_member_state",
            json!({"member":member,"status":state,"reason":"重新分工"}),
        )
    };
    change("paused")?;
    let task = field(&sender, "id");
    let pending = || {
        store.read(|db| {
            one(
                db,
                "SELECT COUNT(*) n FROM jobs WHERE task_id=? AND state='queued'",
                [task],
            )
        })
    };
    assert_eq!(pending()?["n"], 2);
    change("active")?;
    change("disabled")?;
    assert_eq!(pending()?["n"], 0);
    let t = store.write(|db| {
        assert_eq!(
            one(
                db,
                "SELECT count(*) n FROM events WHERE task_id=? AND kind='job.failed'",
                [task]
            )?["n"],
            2
        );
        assert!(
            !db.prepare("SELECT 1 FROM events WHERE task_id=? AND kind='task.failed'")?
                .exists([task])?
        );
        finish(db, &sender)?;
        assert_eq!(
            one(
                db,
                "SELECT count(*) n FROM events WHERE task_id=? AND kind='task.failed'",
                [task]
            )?["n"],
            1
        );
        assert_eq!(
            one(
                db,
                "SELECT count(*) n FROM events WHERE task_id=? AND kind='job.unassigned'",
                [task]
            )?["n"],
            2
        );
        assert_eq!(
            one(
                db,
                "SELECT count(*) n FROM attempts WHERE task_id=? AND state='delivered'",
                [task]
            )?["n"],
            2
        );
        one(db, "SELECT * FROM tasks WHERE id=?", [task])
    })?;
    assert_eq!(t["state"], "failed");
    environment::cleanup(store, &t)?;
    lab.call(
        &lab.core,
        "e0_group_release",
        json!({"group":group,"reason":"完成交接"}),
    )?;
    store.write(ensemble::settle)?;
    assert!(lab.host.release_group(&lab.lifecycle(&group)?)?);
    assert_eq!(lab.lifecycle(&group)?["stage"], "released");
    assert!(!work(&store.root, &group).exists());
    Ok(())
}

#[test]
fn unknown_turn_keeps_its_receipt_and_releases_the_unclaimed_tail() -> Result<()> {
    let lab = Lab::new()?;
    let group = lab.setup()?;
    let store = &lab.host.store;
    lab.call(
        &lab.core,
        "e0_group_message",
        json!({"group":group,"text":"核对生效结果"}),
    )?;
    let turn = start(store, &group, "group_message")?;
    let task = field(&turn, "id");
    lab.call(&turn, "e0_check_request", json!({"text":"核对结果"}))?;
    let t = store.write(|db| {
        queue::unknown(db, field(&turn, "job_id"), "效果未知，待核对")?;
        assert_eq!(
            one(
                db,
                "SELECT state FROM jobs WHERE task_id=? AND kind='check'",
                [task]
            )?["state"],
            "stopped"
        );
        one(db, "SELECT * FROM tasks WHERE id=?", [task])
    })?;
    assert_eq!(t["state"], "unknown");
    environment::cleanup(store, &t)?;
    lab.call(
        &lab.core,
        "e0_group_release",
        json!({"group":group,"reason":"归档失联事实"}),
    )?;
    store.write(|db| {
        finish(db, &lab.core)?;
        ensemble::settle(db)?;
        assert!(queue::recover(db)?.is_empty());
        Ok(())
    })?;
    assert!(lab.host.release_group(&lab.lifecycle(&group)?)?);
    assert_eq!(lab.lifecycle(&group)?["stage"], "released");
    store.read(|db| {
        assert_eq!(
            one(db, "SELECT state FROM tasks WHERE id=?", [task])?["state"],
            "unknown"
        );
        assert_eq!(
            one(
                db,
                "SELECT state FROM attempts WHERE id=?",
                [field(&turn, "attempt_id")]
            )?["state"],
            "unknown"
        );
        assert_eq!(
            one(
                db,
                "SELECT count(*) n FROM events WHERE task_id=? AND kind='turn.unknown'",
                [task]
            )?["n"],
            1
        );
        assert_eq!(
            one(
                db,
                "SELECT count(*) n FROM attempts WHERE task_id=?",
                [task]
            )?["n"],
            1
        );
        assert_eq!(
            one(
                db,
                "SELECT state FROM jobs WHERE task_id=? AND kind='check'",
                [task]
            )?["state"],
            "stopped"
        );
        Ok(())
    })?;
    Ok(())
}

#[test]
fn paused_unissued_claim_waits_after_recovery() -> Result<()> {
    let lab = Lab::new()?;
    lab.call(
        &lab.core,
        "e0_task_delegate",
        json!({"item_id":lab.plan(&["领取"])?[0],"member":"re-1","text":"领取后尚未发出"}),
    )?;
    let task = field(&lab.core, "id");
    let store = &lab.host.store;
    let pending = store.write(|db| {
        let job = one(
            db,
            "SELECT id FROM jobs WHERE task_id=? AND kind='delegate'",
            [task],
        )?;
        queue::claim(db, field(&job, "id"), false)
    })?;
    lab.call(
        &lab.core,
        "e0_member_state",
        json!({"member":"re-1","status":"paused","reason":"暂停核对"}),
    )?;
    store.write(|db| {
        finish(db, &lab.core)?;
        assert!(queue::recover(db)?.is_empty());
        let row=one(db,"SELECT t.state,t.progress,j.state job,a.state attempt FROM tasks t JOIN jobs j ON j.task_id=t.id
                JOIN attempts a ON a.id=j.attempt_id WHERE a.id=?", [field(&pending,"attempt_id")])?;
        assert_eq!(row["state"],"waiting");
        assert!(field(&row,"progress").contains("成员已暂停"));
        assert_eq!(row["job"],"queued");
        assert_eq!(row["attempt"],"unissued");
        Ok(())
    })
}

#[test]
fn disabled_member_answer_across_restart_is_kept_without_delivery() -> Result<()> {
    let lab = Lab::new()?;
    let store = &lab.host.store;
    let root = store.root.clone();
    lab.call(
        &lab.core,
        "e0_task_delegate",
        json!({"item_id":lab.plan(&["核查依据"])?[0],"member":"re-1","text":"核查依据"}),
    )?;
    let turn = start(store, "core", "delegate")?;
    let attempt = field(&turn, "attempt_id");
    store.write(|db| {
        finish(db, &lab.core)?;
        assert!(queue::returned(
            db,
            field(&turn, "job_id"),
            attempt,
            "停用前收到的答复"
        )?);
        // 历史进程的停用和已收原生答复都已落盘，业务交付还没开始。
        db.execute("UPDATE members SET status='disabled' WHERE id='re-1'", [])?;
        Ok(())
    })?;
    for _ in 0..2 {
        let restarted = Runtime::new(Store::create(&root)?, PathBuf::new())?;
        restarted.store.read(|db| {
            let answer = one(
                db,
                "SELECT state,output FROM attempts WHERE id=?",
                [attempt],
            )?;
            assert_eq!(answer["state"], "answered");
            assert_eq!(answer["output"], "停用前收到的答复");
            assert_eq!(
                one(
                    db,
                    "SELECT count(*) n FROM events WHERE attempt_id=? AND kind='job.failed'",
                    [attempt]
                )?["n"],
                1
            );
            assert_eq!(
                one(
                    db,
                    "SELECT count(*) n FROM messages WHERE task_id=? AND kind='answer'",
                    [field(&turn, "id")]
                )?["n"],
                0
            );
            assert_eq!(
                one(
                    db,
                    "SELECT count(*) n FROM events WHERE attempt_id=? AND kind='turn.late'",
                    [attempt]
                )?["n"],
                1
            );
            assert_eq!(
                one(
                    db,
                    "SELECT state FROM tasks WHERE id=?",
                    [field(&turn, "id")]
                )?["state"],
                "failed"
            );
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
fn closing_docker_rechecks_the_affected_task_and_preserves_independent_tasks() -> Result<()> {
    let lab = Lab::new()?;
    let store = &lab.host.store;
    let items = lab.plan(&["检查容器接口"])?;
    let group = lab.temporary(&items[0])?;
    store.write(|db| {
        let p = control::apply(
            db,
            &store.root,
            &json!({"id":lab.goal,"rev":1,"action":"grant","grant":{"roots":[],"runtimes":{"ios_simulator":false,"docker":true}}}),
        )?;
        assert_eq!(p["pending"], true);
        crate::approval::tests::sign_for_test(db, &store.root, &p)
    })?;
    let request = lab.call(
        &lab.core,
        "e0_task_delegate",
        json!({"group":group,"item_id":items[0],"rev":1,"text":"检查容器接口"}),
    )?;
    let wide = start(store, &group, "group_delegate")?;
    lab.call(
        &wide,
        "e0_task_claim",
        json!({"delegation":request["id"],"rev":request["rev"]}),
    )?;
    assert_eq!(parsed(field(&wide, "grants"))["runtimes"]["docker"], true);
    lab.call(&wide, "e0_check_request", json!({"text":"核对容器草案"}))?;
    let check = start(store, &group, "check")?;
    assert_eq!(wide["id"], check["id"]);
    assert_ne!(wide["worker"], check["worker"]);
    assert_eq!(parsed(field(&check, "grants"))["runtimes"]["docker"], false);
    let timeline = observer::query(store, &json!({"kind":"events"}))?;
    assert!(
        timeline["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["attempt_id"] == wide["attempt_id"]
                && e["kind"] == "turn.intent"
                && field(e, "summary").contains("运行环境 Docker"))
    );
    store.write(|db| {
        let change = control::apply(
            db,
            &store.root,
            &json!({"id":lab.goal,"rev":2,"action":"grant","grant":{"roots":[],"runtimes":{"ios_simulator":false,"docker":false}}}),
        )?;
        assert_ne!(change["pending"], true);
        assert!(queue::current(
            db,
            field(&lab.core, "job_id"),
            field(&lab.core, "attempt_id")
        )?);
        assert!(!queue::current(
            db,
            field(&wide, "job_id"),
            field(&wide, "attempt_id")
        )?);
        assert!(!queue::returned(
            db,
            field(&wide, "job_id"),
            field(&wide, "attempt_id"),
            "旧结果"
        )?);
        assert!(!queue::returned(
            db,
            field(&check, "job_id"),
            field(&check, "attempt_id"),
            "按旧草案出具的检查意见"
        )?);
        Ok(())
    })?;
    let next = start(store, &group, "reconsider")?;
    assert_eq!(next["id"], wide["id"]);
    assert_eq!(next["worker"], wide["worker"]);
    assert_eq!(parsed(field(&next, "grants"))["runtimes"]["docker"], false);
    Ok(())
}
