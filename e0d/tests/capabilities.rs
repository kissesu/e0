//! 每个用例独立创建临时库，走真实领取、复核、登记和能力授权流程。
//! 测试替身只在临时目录运行测试脚本，按官方事件形状提交输出，不使用模型或用户会话。
use anyhow::Result;
use e0d::{
    control,
    db::{Store, event, field, id, one, query},
    ensemble, environment, ingress, observer, queue, view,
};
use rusqlite::params;
use serde_json::{Value, json};
use std::{fs, process::Command};
use tempfile::TempDir;

struct Lab {
    _dir: TempDir,
    store: Store,
    project: String,
}

impl Lab {
    fn new() -> Result<Self> {
        let dir = tempfile::Builder::new().prefix("能力 隔离 ").tempdir()?;
        let store = Store::create(dir.path())?;
        store.write(|db| ensemble::init(db, &store.root))?;
        let mut lab = Lab {
            _dir: dir,
            store,
            project: String::new(),
        };
        lab.project = lab.create_project()?;
        Ok(lab)
    }
    fn create_project(&self) -> Result<String> {
        let job = self.send("", "核查项目事件")?;
        let result = self.call(
            &job,
            "e0_project_create",
            json!({"name":"校验项目","goal":"及时发现缺口"}),
        )?;
        Ok(field(&result, "id").to_owned())
    }
    fn start(&self, key: &str) -> Result<Value> {
        self.store.write(|db| {
            let mut t = queue::claim(db, key, false)?;
            t["context"] = json!(ensemble::context(db, key)?);
            queue::begin(db, key, field(&t, "attempt_id"))?;
            Ok(t)
        })
    }
    fn send(&self, project: &str, text: &str) -> Result<Value> {
        let job = self.store.write(|db| {
            let entry = ingress::send(db, &json!({"project_id":project,"text":text}))?;
            let task = field(&entry, "task_id");
            ensemble::capture(db, &self.store.root, task)?;
            one(db, "SELECT id FROM jobs WHERE task_id=?", [task])
        })?;
        self.start(field(&job, "id"))
    }
    fn next(&self) -> Result<Value> {
        self.send(&self.project, "核查本次数据")
    }
    fn invoke(&self, job: &Value, call: &str, name: &str, args: Value) -> Result<Value> {
        self.store.write(|db| {
            ensemble::call(
                db,
                &self.store.root,
                field(job, "job_id"),
                call,
                name,
                &args,
            )
        })
    }
    fn call(&self, job: &Value, name: &str, args: Value) -> Result<Value> {
        self.invoke(job, &id("tool"), name, args)
    }
    fn emit(&self, job: &Value, item: Value) -> Result<String> {
        self.store.write(|db| {
            let key = event(
                db,
                "receipt",
                field(job, "id"),
                field(job, "worker"),
                json!({"attempt_id":job["attempt_id"],
                "stage":"completed","action_id":id("cmd"),"item":item}),
            )?;
            ensemble::ability_receipt(db, &self.store.root, &key)?;
            Ok(key)
        })
    }
    fn paths(&self, job: &Value) -> Result<Vec<std::path::PathBuf>> {
        self.store
            .read(|db| ensemble::ability_paths(db, &self.store.root, field(job, "job_id")))
    }
    fn active(&self) -> Result<Vec<String>> {
        self.store.read(ensemble::active_abilities)
    }
    fn candidate(&self, job: &Value, tag: &str) -> Result<Value> {
        let shared = environment::work(&self.store.root, field(job, "group_id"));
        let script = format!(
            "{}\n// 修订 {tag}\n",
            include_str!("../../desktop/scripts/audit.mjs")
        );
        fs::write(shared.join("audit.mjs"), &script)?;
        let submitted = self.call(
            job,
            "e0_result_submit",
            json!({"text":"形成可执行文件","evidence":"覆盖正常和断链","path":"audit.mjs"}),
        )?;
        let artifact = &submitted["artifact"];
        let request = self.call(
            job,
            "e0_verify_request",
            json!({"text":"独立复测","artifact":artifact}),
        )?;
        let verifier = self.start(field(&request, "job_id"))?;
        let scratch = environment::scratch(
            &self.store.root,
            field(&verifier, "id"),
            field(&verifier, "worker"),
        );
        fs::create_dir_all(&scratch)?;
        fs::write(scratch.join("audit.mjs"), &script)?;
        let mut events = (1..=8)
            .map(|n| json!({"seq":n,"hash":format!("r{n}"),"prev_hash":format!("r{}",n-1)}))
            .collect::<Vec<_>>();
        fs::write(scratch.join("events.json"), json!(events).to_string())?;
        events.remove(3);
        for broken in ["broken.json", "gap.json"] {
            fs::write(scratch.join(broken), json!(events).to_string())?;
        }
        let mut observations = vec![];
        for files in [json!(["broken.json"]), json!(["events.json", "gap.json"])] {
            let code = format!(
                "import cp from 'node:child_process'; console.log(({files}).map(f=>{{const r=cp.spawnSync('node',['--preserve-symlinks-main','audit.mjs',f],{{encoding:'utf8'}});return f+' '+r.stdout.trim()+' 退出 '+r.status}}).join('，'));"
            );
            let result = Command::new("node")
                .args(["--input-type=module", "--eval", &code])
                .current_dir(&scratch)
                .output()?;
            assert!(result.status.success());
            let observed = String::from_utf8(result.stdout)?.trim().to_owned();
            self.emit(
                &verifier,
                json!({"type":"mcpToolCall","server":"node_repl","tool":"js","status":"completed",
                "arguments":{"code":code},"result":{"content":[{"type":"text","text":observed}]}}),
            )?;
            observations.push(observed);
        }
        assert_eq!(
            observations,
            [
                "broken.json 缺口 4 退出 1",
                "events.json 连续 8 退出 0，gap.json 缺口 4 退出 1"
            ]
        );
        let checked=self.call(&verifier,"e0_verification_submit",json!({"method":"独立重跑","expected":"检测首个缺口","observed":"定位相符",
            "failure_observed":observations[0],"regression_observed":observations[1],"scope":"事件数组","gaps":"不验签","verdict":"supported"}))?;
        assert_eq!(checked["verdict"], "supported");
        Ok(
            json!({"artifact":artifact,"verification":checked["id"],"name":"检查事件序列","gap":"事件可能少一条","failure":"断链",
            "previous":"只数条数","scope":"顺序事件","limits":"不验证签名","input":"JSON 文件名","output":"首个缺口或总数",
            "runner":"node","requirements":"本机 Node","failure_observed":observations[0],"regression_observed":observations[1]}),
        )
    }
    fn register(&self) -> Result<Value> {
        let spec = self.candidate(&self.next()?, "初版")?;
        let owner = self.next()?;
        let registered = self.invoke(&owner, "reg", "e0_ability_register", spec.clone())?;
        assert_eq!(
            self.invoke(&owner, "reg", "e0_ability_register", spec)?,
            registered
        );
        assert!(self.paths(&owner)?.is_empty());
        Ok(registered)
    }
}

#[test]
fn separate_registration_search_selection_and_a_local_command_receipt() -> Result<()> {
    let lab = Lab::new()?;
    let revision = lab.register()?;
    let key = field(&revision, "id");
    assert_eq!(lab.active()?, [key]);
    let job = lab.next()?;
    assert!(field(&job, "context").contains("e0_ability_search"));
    let paths = lab.paths(&job)?;
    assert_eq!(paths.len(), 1);
    assert!(paths[0].starts_with(lab.store.root.join("artifacts")));
    let search = lab.call(&job, "e0_ability_search", json!({"query":"事件"}))?;
    assert_eq!(search["abilities"][0]["id"], key);
    let pick = lab.call(
        &job,
        "e0_ability_use",
        json!({"id":key,"args":["test.json"],"reason":"验证新事件","discovery":search["id"]}),
    )?;
    let command = field(&pick, "command");
    assert!(command.contains(" node --preserve-symlinks-main '"));
    let work = environment::work(&lab.store.root, "core");
    fs::write(work.join("test.json"), "[]")?;
    let mut receipt = json!({"type":"commandExecution","status":"completed","exitCode":0,"command":format!("echo '{command}'"),"aggregatedOutput":"连续 0"});
    lab.emit(&job, receipt.clone())?;
    let status = || {
        lab.store.read(|db| {
            one(
                db,
                "SELECT * FROM ability_calls WHERE id=?",
                [field(&pick, "call")],
            )
        })
    };
    assert_eq!(status()?["state"], "pending");
    let independent = lab.next()?;
    receipt["command"] = json!(command);
    lab.emit(&independent, receipt.clone())?;
    assert_eq!(status()?["state"], "pending");
    let actual = Command::new("/bin/sh")
        .args(["-c", command])
        .current_dir(&work)
        .output()?;
    assert!(actual.status.success());
    assert_eq!(String::from_utf8(actual.stdout)?.trim(), "连续 0");
    receipt["command"] = json!(format!("/bin/zsh -lc '{}'", command.replace('\'', "'\\''")));
    let accepted = lab.emit(&job, receipt.clone())?;
    lab.emit(&job, receipt)?;
    let consumed = status()?;
    assert_eq!(consumed["state"], "completed");
    assert_eq!(consumed["receipt"], accepted);
    let feedback = lab.call(
        &job,
        "e0_ability_evidence",
        json!({"call":pick["call"],"observed":"连续 0","limits":"未核实跨批次数据"}),
    )?;
    assert_eq!(feedback["verdict"], "unknown");
    assert_eq!(feedback["independent"], false);
    fs::write(work.join("结果.txt"), "连续 0")?;
    let result = lab.call(
        &job,
        "e0_result_submit",
        json!({"text":"本轮交付","path":"结果.txt","evidence":"核对实际回执"}),
    )?;
    let verify = lab.call(
        &job,
        "e0_verify_request",
        json!({"text":"独立重算","artifact":result["artifact"]}),
    )?;
    let verifier = lab.start(field(&verify, "job_id"))?;
    let script = lab.paths(&verifier)?[0].join("audit.mjs");
    let rerun = Command::new("node")
        .arg("--preserve-symlinks-main")
        .arg(&script)
        .arg(work.join("test.json"))
        .current_dir(lab._dir.path())
        .output()?;
    assert!(rerun.status.success());
    let output = String::from_utf8(rerun.stdout)?;
    lab.emit(&verifier,json!({"type":"commandExecution","status":"completed","exitCode":0,
        "command":format!("node --preserve-symlinks-main '{}' '{}'",script.display(),work.join("test.json").display()),
        "aggregatedOutput":output}))?;
    let check = lab.call(
        &verifier,
        "e0_verification_submit",
        json!({"method":"独立重验","expected":"连续 0",
        "observed":output,"scope":"本次输入","gaps":"尚无跨轮对照","verdict":"supported"}),
    )?;
    let mut evidence = json!({"call":pick["call"],"verification":check["id"],"corrects":feedback["id"],
        "limits":"仅空数组","observed":"并不存在的输出"});
    assert!(
        lab.call(&job, "e0_ability_evidence", evidence.clone())
            .is_err()
    );
    evidence["observed"] = json!("连续 0");
    let confirmed = lab.call(&job, "e0_ability_evidence", evidence)?;
    assert_eq!(confirmed["independent"], true);
    assert_eq!(confirmed["verdict"], "supported");
    fs::write(work.join("其他结果.txt"), "不相干")?;
    let other = lab.call(
        &job,
        "e0_result_submit",
        json!({"text":"其他材料","path":"其他结果.txt","evidence":"独立工作"}),
    )?;
    let disabled = lab.release(&independent, key, "disabled")?;
    lab.store.read(|db| {
        let row = one(
            db,
            "SELECT data FROM events WHERE id=?",
            [field(&disabled, "event")],
        )?;
        let data: Value = serde_json::from_str(field(&row, "data"))?;
        assert_eq!(data["affected"][0]["artifact"], result["artifact"]);
        assert!(
            !data["affected"]
                .to_string()
                .contains(field(&other, "artifact"))
        );
        let count = one(
            db,
            "SELECT count(*) n FROM events WHERE kind='capability.called'",
            [],
        )?;
        assert_eq!(count["n"], 1);
        Ok(())
    })
}
impl Lab {
    fn release(&self, job: &Value, key: &str, state: &str) -> Result<Value> {
        self.call(
            job,
            "e0_ability_state",
            json!({"id":key,"state":state,"reason":"按观察结果调整"}),
        )
    }
    fn share(&self, job: &Value, key: &str, enable: bool) -> Result<Value> {
        self.call(
            job,
            "e0_ability_share",
            json!({"id":key,"enabled":enable,"reason":"其他项目也需复测"}),
        )
    }
    fn approve(&self, entry: &Value) -> Result<Value> {
        self.store.write(|db| {
            control::apply(
                db,
                &self.store.root,
                &json!({"action":"approve","id":entry["decision_id"],"rev":1}),
            )
        })
    }
    fn found(&self, job: &Value) -> Result<Value> {
        Ok(self.call(job, "e0_ability_search", json!({}))?["abilities"].clone())
    }
}

#[test]
fn a_shared_tool_counts_only_receipts_from_the_selected_project() -> Result<()> {
    let lab = Lab::new()?;
    let other = lab.create_project()?;
    let revision = lab.register()?;
    let key = field(&revision, "id");
    let owner = lab.next()?;
    lab.approve(&lab.share(&owner, key, true)?)?;
    let workspace = || lab.store.read(|db| view::read(db, &json!({})));
    assert!(
        workspace()?["projects"]
            .as_array()
            .unwrap()
            .iter()
            .all(|project| project["build"].is_null())
    );
    for project in [&lab.project, &other] {
        let job = lab.send(project, "核实调用")?;
        lab.store.write(|db| {
            event(
                db,
                "accepted",
                field(&job, "id"),
                field(&job, "worker"),
                json!({"attempt_id":job["attempt_id"]}),
            )?;
            Ok(())
        })?;
        let picked = lab.call(
            &job,
            "e0_ability_use",
            json!({"id":key,"args":["test.json"],"reason":"核对选定项目"}),
        )?;
        lab.emit(&job,json!({"type":"commandExecution","status":"completed","exitCode":0,"command":picked["command"]}))?;
    }
    assert!(
        workspace()?["projects"]
            .as_array()
            .unwrap()
            .iter()
            .all(|project| project["build"] == revision["version"])
    );
    for project in [json!(lab.project), json!(other), Value::Null] {
        let expected = if project.is_null() { 2 } else { 1 };
        let read =
            |kind: &str| observer::query(&lab.store, &json!({"kind":kind,"project_id":project}));
        let history = read("abilities")?;
        let calls = history["abilities"][0]["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["kind"] == "call")
            .collect::<Vec<_>>();
        assert_eq!(calls.len(), expected);
        assert!(
            calls
                .iter()
                .all(|e| project.is_null() || e["project_id"] == project)
        );
        let releases = read("versions")?;
        assert_eq!(releases["calls"][0]["count"], expected);
        assert_eq!(releases["calls"][0]["id"], key);
        assert!(field(&releases["versions"][0], "text").contains("接入「"));
        assert!(releases["usage"][0]["tokens"].is_null());
    }
    Ok(())
}

#[test]
fn pending_approval_revocation_and_reconsideration_stay_with_one_revision() -> Result<()> {
    let lab = Lab::new()?;
    let project = lab.create_project()?;
    let revision = lab.register()?;
    let key = field(&revision, "id");
    let source = lab.next()?;
    for fake in [
        json!({"kind":"proposal","title":"伪提议","text":"批复","basis":"越权","share_ability":{"id":key}}),
        json!({"kind":"proposal","title":"伪提议","text":"批复","basis":"越权","grant":{"network":false,"roots":[],"overage":false,"share_ability":{"id":key}}}),
    ] {
        assert!(lab.call(&source, "e0_human_request", fake).is_err());
    }
    let pending = lab.share(&source, key, true)?;
    let hidden = lab.send(&project, "其他项目")?;
    assert_eq!(lab.found(&hidden)?, json!([]));
    assert!(lab.paths(&hidden)?.is_empty());
    assert!(lab.share(&source, key, true).is_err());
    lab.share(&source, key, false)?;
    assert!(lab.approve(&pending).is_err());
    let request = lab.share(&source, key, true)?;
    let card = lab.store.read(|db| {
        one(
            db,
            "SELECT card FROM decisions WHERE id=?",
            [field(&request, "decision_id")],
        )
    })?;
    let card = field(&card, "card");
    assert!(
        card.contains("JSON 文件名")
            && card.contains("首个缺口或总数")
            && card.contains("不验证签名")
    );
    assert!(!card.contains("broken.json") && !card.contains("事件可能少一条"));
    lab.approve(&request)?;
    // 审批后当前任务不会扩展已经固定的清单，下一项工作可用。
    assert!(lab.paths(&hidden)?.is_empty());
    let released = lab.send(&project, "新工作")?;
    let visible = lab.found(&released)?;
    assert_eq!(visible[0]["id"], key);
    assert!(visible[0].get("origin_task").is_none());
    assert!(visible[0].get("verification").is_none());
    assert_eq!(lab.paths(&released)?.len(), 1);
    let pending = lab.call(
        &released,
        "e0_ability_use",
        json!({"id":key,"reason":"独立复测"}),
    )?;
    lab.share(&source, key, false)?;
    let job = lab.store.read(|db| {
        assert!(!queue::current(
            db,
            field(&released, "job_id"),
            field(&released, "attempt_id")
        )?);
        for keep in [&source, &hidden] {
            assert!(queue::current(
                db,
                field(keep, "job_id"),
                field(keep, "attempt_id")
            )?);
        }
        one(
            db,
            "SELECT id FROM jobs WHERE task_id=? AND kind='reconsider' AND state='queued'",
            [field(&released, "id")],
        )
    })?;
    lab.emit(&released,json!({"type":"commandExecution","status":"completed","exitCode":0,"command":pending["command"]}))?;
    let continued = lab.start(field(&job, "id"))?;
    assert!(lab.paths(&continued)?.is_empty());
    assert_eq!(lab.found(&continued)?, json!([]));
    assert!(
        lab.call(
            &continued,
            "e0_ability_use",
            json!({"id":key,"reason":"不能继续"})
        )
        .is_err()
    );
    let current = lab.store.read(|db| {
        one(
            db,
            "SELECT state,receipt FROM ability_calls WHERE id=?",
            [field(&pending, "call")],
        )
    })?;
    assert_ne!(current["state"], "completed");
    assert_eq!(current["receipt"], "");
    lab.approve(&lab.share(&source, key, true)?)?;
    let mut next = lab.candidate(&lab.next()?, "第二版")?;
    next["family"] = revision["family"].clone();
    let updated = lab.call(&source, "e0_ability_register", next)?;
    let other = lab.send(&project, "跨项目授权不随修订转移")?;
    assert_eq!(lab.found(&other)?[0]["id"], key);
    assert_ne!(lab.found(&other)?[0]["id"], updated["id"]);
    assert_eq!(lab.found(&lab.next()?)?[0]["id"], updated["id"]);
    Ok(())
}

#[test]
fn new_tasks_adopt_restore_and_fall_back_without_changing_ongoing_work() -> Result<()> {
    let lab = Lab::new()?;
    let revision = lab.register()?;
    let key = field(&revision, "id");
    let first = lab.next()?;
    let mut next = lab.candidate(&lab.next()?, "联网复测")?;
    next["family"] = revision["family"].clone();
    next["network"] = json!(true);
    let updated = lab.call(&first, "e0_ability_register", next)?;
    let other = field(&updated, "id");
    assert_eq!(lab.active()?, [other]);
    let observed = observer::query(&lab.store, &json!({"kind":"abilities"}))?;
    assert_eq!(observed["abilities"][1]["id"], key);
    assert_eq!(observed["abilities"][1]["status"], "保留对照");
    let limited = lab.next()?;
    assert_eq!(lab.found(&limited)?[0]["id"], key);
    lab.store.write(|db|{
        db.execute("UPDATE projects SET grant_json=json_set(grant_json,'$.network',json('true')) WHERE id=?",[&lab.project])?;
        Ok(())
    })?;
    let online = lab.next()?;
    assert_eq!(lab.found(&online)?[0]["id"], other);
    assert_eq!(lab.found(&limited)?[0]["id"], key);
    assert_eq!(lab.found(&first)?[0]["id"], key);
    lab.release(&online, other, "disabled")?;
    assert!(lab.active()?.is_empty());
    assert!(lab.paths(&lab.next()?)?.is_empty());
    assert_eq!(lab.found(&online)?[0]["id"], other);
    lab.release(&online, other, "deprecated")?;
    let restored = lab.release(&online, key, "active")?;
    assert_eq!(restored["version"], revision["version"]);
    let history = observer::query(&lab.store, &json!({"kind":"versions"}))?;
    let used = history["versions"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["id"] == restored["version"])
        .collect::<Vec<_>>();
    assert_eq!(used.len(), 2);
    assert!(used[0]["to"].is_null() && used[1]["to"].is_i64());
    assert_eq!(used[1]["status"], "保留对照");
    assert!(field(used[0], "text").contains("恢复「"));
    assert_eq!(lab.active()?, [key]);
    assert_eq!(lab.found(&lab.next()?)?[0]["id"], key);
    assert_eq!(lab.found(&online)?[0]["id"], other);
    lab.store.read(|db| {
        let rows = query(
            db,
            "SELECT state FROM ability_selections WHERE family=? ORDER BY seq",
            [field(&revision, "family")],
        )?;
        assert_eq!(
            rows.iter().map(|v| field(v, "state")).collect::<Vec<_>>(),
            ["active", "active", "disabled", "deprecated", "active"]
        );
        let binding = one(
            db,
            "SELECT * FROM ability_bindings WHERE task_id=? AND default_id=?",
            params![field(&limited, "id"), other],
        )?;
        assert_eq!(binding["ability_id"], key);
        assert!(field(&binding, "reason").contains("联网"));
        Ok(())
    })
}

#[test]
fn unverifiable_cases_wrong_identity_and_replaced_bytes_never_count_as_verified_use() -> Result<()>
{
    let lab = Lab::new()?;
    let spec = lab.candidate(&lab.next()?, "候选")?;
    let same = lab.next()?;
    let elsewhere = lab.send(&lab.create_project()?, "其他项目")?;
    assert!(
        lab.call(&elsewhere, "e0_ability_register", spec.clone())
            .is_err()
    );
    for (key, bad) in [
        ("regression_observed", "不存在的结果"),
        ("failure_observed", "缺口"),
        ("runner", "bash"),
        ("verification", "未知复核号"),
    ] {
        let mut args = spec.clone();
        args[key] = json!(bad);
        assert!(lab.call(&same, "e0_ability_register", args).is_err());
    }
    assert!(lab.active()?.is_empty());
    let revision = lab.call(&same, "e0_ability_register", spec)?;
    let use_job = lab.next()?;
    let key = field(&revision, "id");
    let path = lab.paths(&use_job)?[0].clone();
    let candidate = path.join("audit.mjs");
    let valid = fs::read(&candidate)?;
    let side = path.join("未移交的材料");
    fs::write(&side, "不公开")?;
    assert!(lab.paths(&use_job)?.is_empty());
    fs::remove_file(side)?;
    let args = json!({"id":key,"reason":"验证原件"});
    let use_item = lab.invoke(&use_job, "use", "e0_ability_use", args.clone())?;
    fs::write(&candidate, "程序已经替换")?;
    assert!(lab.invoke(&use_job, "use", "e0_ability_use", args).is_err());
    lab.emit(&use_job,json!({"type":"commandExecution","command":use_item["command"],"exitCode":0,"status":"completed"}))?;
    let call = lab.store.read(|db| {
        one(
            db,
            "SELECT * FROM ability_calls WHERE id=?",
            [field(&use_item, "call")],
        )
    })?;
    assert_eq!(call["state"], "unknown");
    assert!(
        lab.call(
            &use_job,
            "e0_ability_evidence",
            json!({"call":call["id"],"observed":"没有重现","limits":"无法确认"})
        )
        .is_err()
    );
    assert!(lab.paths(&lab.next()?)?.is_empty());
    lab.release(&same, key, "disabled")?;
    assert!(lab.release(&same, key, "active").is_err());
    fs::write(&candidate, valid)?;
    lab.release(&same, key, "active")?;
    let next = lab.next()?;
    let absent = lab.call(&next, "e0_ability_search", json!({"query":"找不到它"}))?;
    assert!(
        lab.call(
            &next,
            "e0_ability_use",
            json!({"id":key,"reason":"不存在的发现来源","discovery":absent["id"]})
        )
        .is_err()
    );
    Ok(())
}
#[test]
fn source_restrictions_survive_registration_references_and_cross_group_calls() -> Result<()> {
    let lab = Lab::new()?;
    let core = lab.next()?;
    let create = |name: &str| -> Result<String> {
        let group = lab.call(
            &core,
            "e0_group_create",
            json!({"name":name,"mission":"独立核查","work_scope":"本项目","reason":"在原范围复现"}),
        )?;
        let key = field(&group, "id");
        fs::create_dir_all(environment::work(&lab.store.root, key))?;
        lab.store
            .write(|db| ensemble::prepared(db, &lab.store.root, key))?;
        Ok(key.to_owned())
    };
    let author = create("提供方")?;
    let peer = create("复用方")?;
    let hidden = create("未授权方")?;
    let post = lab.call(
        &core,
        "e0_board_post",
        json!({"type":"work","text":"定向核查","groups":[author,peer]}),
    )?;
    let notice = post["deliveries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["group"] == author)
        .unwrap();
    let recipient = lab.start(field(notice, "target_job"))?;
    let accepted = lab.call(
        &recipient,
        "e0_task_claim",
        json!({"public_task":post["public_task"],"rev":post["rev"]}),
    )?;
    let origin = lab.start(field(&accepted, "job"))?;
    let spec = lab.candidate(&origin, "只供受众")?;
    let revision = lab.call(&origin, "e0_ability_register", spec)?;
    let key = field(&revision, "id");
    let current = lab.next()?;
    assert!(lab.share(&current, key, true).is_err());
    let reference = json!([{"kind":"capability","id":key}]);
    assert!(
        lab.call(
            &current,
            "e0_board_post",
            json!({"type":"result","text":"扩大范围","refs":reference})
        )
        .is_err()
    );
    let allowed = lab.call(
        &current,
        "e0_board_post",
        json!({"type":"result","text":"受众内使用","refs":reference,"groups":[peer]}),
    )?;
    let consumer = lab.start(field(&allowed["deliveries"][0], "target_job"))?;
    assert_eq!(lab.found(&consumer)?[0]["id"], key);
    assert_eq!(lab.paths(&consumer)?.len(), 1);
    assert!(lab.release(&consumer, key, "disabled").is_err());
    lab.call(&consumer, "e0_board_read", json!({"post":allowed["id"]}))?;
    let read = lab.store.read(|db| {
        one(
            db,
            "SELECT id FROM events WHERE kind='board.read' AND read_of=? AND task_id=?",
            params![field(&allowed, "id"), field(&consumer, "id")],
        )
    })?;
    let select = json!({"id":key,"reason":"独立使用","discovery":read["id"]});
    lab.invoke(&consumer, "choice", "e0_ability_use", select.clone())?;
    let outside = lab.call(
        &current,
        "e0_group_message",
        json!({"group":hidden,"text":"独立事项"}),
    )?;
    let outsider = lab.start(field(&outside, "target_job"))?;
    assert_eq!(lab.found(&outsider)?, json!([]));
    assert!(lab.paths(&outsider)?.is_empty());
    assert!(
        lab.call(&outsider, "e0_ability_use", select.clone())
            .is_err()
    );
    lab.store.write(|db| {
        db.execute(
            "UPDATE groups SET scope=json_set(scope,'$.board_read',json('false')) WHERE id=?",
            [&peer],
        )?;
        Ok(())
    })?;
    assert!(lab.paths(&consumer)?.is_empty());
    assert!(
        lab.invoke(&consumer, "choice", "e0_ability_use", select)
            .is_err()
    );
    Ok(())
}
