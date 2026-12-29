//! 真实 SQLite 队列、配置、工作目录和本机 awk。仅模拟供应商的回执格式，不启动账号或正式服务。
use anyhow::{Context, Result};
use e0d::{
    db::{self, Store, field, one, parsed},
    ensemble, environment, ingress, queue,
};
use rusqlite::params;
use serde_json::{Value, json};
use std::{fs, path::PathBuf, process::Command};
use tempfile::TempDir;

const BROKEN: &str = r#"$1=="恢复" && !seen[$2]++ {r++}
END {print "恢复=" (r+0); print "新增=0"}"#;
const FIXED: &str = r#"!seen[$2]++ {count[$1]++}
END {print "恢复=" (count["恢复"]+0); print "新增=" (count["新增"]+0)}"#;

struct Lab {
    _dir: TempDir,
    store: Store,
    work: PathBuf,
}
impl Lab {
    fn new() -> Result<Self> {
        let dir = tempfile::tempdir()?;
        let store = Store::create(dir.path())?;
        store.write(|db| ensemble::init(db, &store.root))?;
        let work = environment::work(&store.root, "core");
        environment::init(&work)?;
        fs::write(work.join("事件.txt"), "恢复 A\n恢复 A\n新增 B\n")?;
        fs::write(work.join("区分.awk"), BROKEN)?;
        Ok(Self {
            _dir: dir,
            store,
            work,
        })
    }
    fn send(&self, args: Value) -> Result<Value> {
        let input = self.store.write(|db| ingress::send(db, &args))?;
        self.start(field(&input, "task_id"), "human")
    }
    fn start(&self, task: &str, kind: &str) -> Result<Value> {
        self.store.write(|db|{
            let job:String=db.query_row("SELECT id FROM jobs WHERE task_id=? AND kind=? AND state='queued' ORDER BY rowid LIMIT 1",
                params![task,kind],|r|r.get(0)).with_context(||format!("没有待领取的 {kind}"))?;
            let mut record=queue::claim(db,&job,false)?;
            ensemble::capture(db,&self.store.root,task)?;
            record["context"]=ensemble::context(db,&job)?.into();
            queue::begin(db,&job,field(&record,"attempt_id"))?;
            Ok(record)
        })
    }
    fn finish(&self, job: &Value, text: &str) -> Result<bool> {
        let id = field(job, "job_id");
        let attempt = field(job, "attempt_id");
        self.store.write(|db| {
            assert!(queue::returned(db, id, attempt, text)?);
            let visible = ensemble::finish(db, &self.store.root, id, text)?;
            if visible {
                db::message(
                    db,
                    field(job, "id"),
                    field(job, "worker"),
                    "answer",
                    text,
                    json!({}),
                )?;
            }
            assert!(queue::delivered(db, id, attempt)?);
            Ok(visible)
        })
    }
    fn call(&self, job: &Value, name: &str, args: Value) -> Result<Value> {
        ensemble::prepare_call(&self.store, field(job, "job_id"), &db::id("C"), name, &args)?.run()
    }
    fn event(&self, id: &str) -> Result<Value> {
        self.store.read(|db| {
            let mut row = one(db, "SELECT * FROM events WHERE id=?", [id])?;
            row["data"] = parsed(field(&row, "data"));
            Ok(row)
        })
    }
    fn task(&self, id: &str) -> Result<Value> {
        self.store
            .read(|db| one(db, "SELECT * FROM tasks WHERE id=?", [id]))
    }
    fn artifact(&self, id: &str) -> Result<Value> {
        self.store
            .read(|db| one(db, "SELECT * FROM artifacts WHERE id=?", [id]))
    }
    fn count(&self, task: &str, kind: &str) -> Result<i64> {
        self.store.read(|db| {
            Ok(db.query_row(
                "SELECT count(*) FROM events WHERE task_id=? AND kind=?",
                params![task, kind],
                |r| r.get(0),
            )?)
        })
    }
    fn receipt(&self, job: &Value, mut data: Value) -> Result<String> {
        data["attempt_id"] = job["attempt_id"].clone();
        data["action"] = db::id("tool").into();
        self.store
            .write(|db| db::event(db, "receipt", field(job, "id"), field(job, "worker"), data))
    }
    fn run(&self, job: &Value) -> Result<(String, String)> {
        let cwd = self
            .store
            .root
            .join("drafts")
            .join(field(job, "attempt_id"));
        fs::create_dir_all(&cwd)?;
        let script = if self.work.join("修复.awk").is_file() {
            "修复.awk"
        } else {
            "区分.awk"
        };
        let output = Command::new("/usr/bin/awk")
            .current_dir(&cwd)
            .env_clear()
            .arg("-f")
            .arg(self.work.join(script))
            .arg(self.work.join("事件.txt"))
            .output()?;
        assert!(output.status.success());
        let stdout = String::from_utf8(output.stdout)?;
        let id=self.receipt(job,json!({"stage":"completed","item":{"type":"commandExecution","command":format!("awk -f {script} 事件.txt"),
             "cwd":cwd,"aggregatedOutput":stdout,"exitCode":output.status.code(),"status":"completed"}}))?;
        Ok((id, stdout))
    }
    fn submit(&self, job: &Value, correction: &str) -> Result<Value> {
        let mut args = json!({"name":"判断脚本","path":"区分.awk","text":"区分已恢复和真正新增的决定","evidence":"按原始三条输入重跑"});
        if self.work.join("修复.awk").is_file() {
            args["name"] = "修复后的判断".into();
            args["path"] = "修复.awk".into();
        }
        if !correction.is_empty() {
            args["repair"] = json!({"correction":correction,"cause_type":"implementation","diagnosis":"错误地忽略了所有新决定",
               "failure_case":"独立的新决定应单独计入","regression_case":"重复恢复只计一次"});
        }
        self.call(job, "e0_result_submit", args)
    }
    fn fixture(&self) -> Result<(Value, Value, Value)> {
        let job = self.send(json!({"text":"核对重复恢复和真正的新决定"}))?;
        let old = self.submit(&job, "")?;
        let correction = self.call(
            &job,
            "e0_correction",
            json!({"artifact":old["artifact"],"text":"遗漏新决定","evidence":"新增为零"}),
        )?;
        fs::write(self.work.join("区分.awk"), FIXED)?;
        let new = self.submit(&job, field(&correction, "id"))?;
        let ve = self.start(field(&job, "id"), "verify")?;
        Ok((job, new, ve))
    }
}
fn report() -> Value {
    json!({"method":"在独立目录运行同一脚本","expected":"恢复和新增各一个","observed":"恢复和新增各一个","scope":"同一输入",
        "gaps":"其他输入尚未观察","verdict":"supported","failure_observed":"新增=1","regression_observed":"恢复=1"})
}

#[test]
fn reopen_real_candidate_preserve_error_and_propagate_only_to_users_of_old_result() -> Result<()> {
    let lab = Lab::new()?;
    let owner = lab.send(json!({"text":"恢复同一任务只能计一次，新决定也要识别"}))?;
    let task = field(&owner, "id");
    let original = lab.submit(&owner, "")?;
    let old_id = field(&original, "artifact");
    let old_entry = lab.event(field(&original, "id"))?;
    let first = lab.call(
        &owner,
        "e0_task_create",
        json!({"title":"汇总","reason":"汇总输出","dependencies":[task]}),
    )?;
    let second = lab.call(
        &owner,
        "e0_task_create",
        json!({"title":"复用汇总","reason":"下游报告","dependencies":[first["id"]]}),
    )?;
    let unrelated = lab.call(
        &owner,
        "e0_task_create",
        json!({"title":"独立调查","reason":"不同材料"}),
    )?;
    assert!(lab.finish(&owner, "判断已通过")?);
    lab.finish(&lab.start(task, "review")?, "原检查未发现问题")?;
    let dependent = lab.start(field(&first, "id"), "autonomous")?;
    fs::write(lab.work.join("汇总.txt"), "新增为零")?;
    let report_artifact = lab.call(
        &dependent,
        "e0_result_submit",
        json!({"path":"汇总.txt","text":"汇总","evidence":"使用上游结果"}),
    )?;
    lab.finish(&dependent, "汇总已交付")?;
    lab.finish(&lab.start(field(&first, "id"), "review")?, "已检查汇总")?;
    for t in [&second, &unrelated] {
        lab.finish(&lab.start(field(t, "id"), "autonomous")?, "已交付")?;
    }
    assert_eq!(lab.task(task)?["state"], "done");
    let discoverer =
        lab.send(json!({"task_id":task,"text":"新增的 B 不应丢失","intent":"team_error"}))?;
    let (counterexample, output) = lab.run(&discoverer)?;
    assert_eq!(output, "恢复=1\n新增=0\n");
    let correction = lab.call(
        &discoverer,
        "e0_correction",
        json!({"task":task,"artifact":old_id,"text":"漏掉新决定","evidence":output}),
    )?;
    let correction_id = field(&correction, "id");
    let event = lab.event(correction_id)?;
    assert_eq!(event["task_id"], task);
    assert_eq!(event["corrects"], original["id"]);
    assert_eq!(event["data"]["source"], owner["source"]);
    assert_eq!(event["data"]["trigger"], discoverer["source"]);
    assert_eq!(event["data"]["trigger_receipts"][0]["id"], counterexample);
    assert_eq!(event["data"]["affected_tasks"].as_array().unwrap().len(), 2);
    assert!(
        event["data"]["affected_artifacts"]
            .as_array()
            .unwrap()
            .contains(&report_artifact["artifact"])
    );
    lab.finish(&discoverer, "原任务已经重新打开")?;
    for id in [task, field(&first, "id"), field(&second, "id")] {
        assert_eq!(lab.task(id)?["rev"], 2);
        assert_eq!(lab.task(id)?["state"], "queued");
    }
    assert_eq!(lab.task(field(&unrelated, "id"))?["rev"], 1);
    assert_eq!(lab.artifact(old_id)?["status"], "需要修正");
    let repair = lab.start(task, "repair")?;
    assert!(field(&repair, "context").contains(correction_id));
    fs::write(lab.work.join("修复.awk"), FIXED)?;
    let (proof, _) = lab.run(&repair)?;
    let fixed = lab.submit(&repair, correction_id)?;
    assert_eq!(fixed["verify"]["recipient"], "ve-1");
    assert_eq!(fixed["review"]["recipient"], "ch-1");
    assert!(!lab.finish(&repair, "等待复测")?);
    let repair_data = lab.event(field(&fixed, "repair"))?;
    assert_eq!(repair_data["data"]["correction"], correction_id);
    assert_eq!(repair_data["data"]["previous_artifact"], old_id);
    assert_eq!(repair_data["data"]["receipts"][0]["id"], proof);
    let ve = lab.start(task, "verify")?;
    assert!(field(&ve, "context").contains("重复恢复只计一次"));
    let (receipt, replay) = lab.run(&ve)?;
    assert_eq!(replay, "恢复=1\n新增=1\n");
    let verified = lab.call(&ve, "e0_verification_submit", report())?;
    assert_eq!(verified["verdict"], "supported");
    let evidence = lab.event(field(&verified, "id"))?;
    assert_eq!(evidence["data"]["correction"], correction_id);
    assert_eq!(evidence["data"]["repair"], fixed["repair"]);
    assert_eq!(evidence["data"]["receipts"], json!([{"id":receipt}]));
    assert_eq!(evidence["data"]["failure_receipts"], json!([receipt]));
    assert_eq!(evidence["data"]["regression_receipts"], json!([receipt]));
    assert_eq!(evidence["data"]["rev"], 2);
    assert_eq!(evidence["member_id"], "ve-1");
    let saved = lab.artifact(field(&fixed, "artifact"))?;
    assert_eq!(saved["status"], "已验证");
    assert_eq!(saved["name"], "修复后的判断");
    assert_eq!(saved["supersedes"], old_id);
    let creation = lab.store.read(|db| {
        one(
            db,
            "SELECT json_extract(data,'$.path') path,json_extract(data,'$.supersedes') supersedes
        FROM events WHERE kind='artifact.created' AND json_extract(data,'$.artifact_id')=?",
            [field(&fixed, "artifact")],
        )
    })?;
    assert_eq!(creation, json!({"path":"修复.awk","supersedes":old_id}));
    assert_eq!(saved["hash"], db::sha(FIXED));
    assert_eq!(
        fs::read_to_string(field(&lab.artifact(old_id)?, "path"))?,
        BROKEN
    );
    assert_eq!(lab.event(field(&original, "id"))?, old_entry);
    lab.finish(&ve, "两种条件均已核对")?;
    lab.finish(&lab.start(task, "review")?, "完成检查")?;
    let owner = lab.start(task, "feedback")?;
    assert!(field(&owner, "context").contains(&receipt));
    assert!(lab.finish(&owner, "已按原要求修复并复测")?);
    assert_eq!(lab.count(task, "correction.verified")?, 1);
    for child in [&first, &second] {
        assert_eq!(lab.count(field(child, "id"), "correction.propagated")?, 2);
        let next = lab.start(field(child, "id"), "repair")?;
        assert!(field(&next, "context").contains(field(&verified, "id")));
        lab.finish(&next, "已重新判断")?;
    }
    let repeated = lab.send(json!({"task_id":task,"text":"另一条新增与旧决定同名时仍然丢失"}))?;
    let again = lab.call(
        &repeated,
        "e0_correction",
        json!({"task":task,"corrects":verified["id"],"text":"原方法忽略同名的独立决定",
          "evidence":"重复使用 A 的新增被误判","previous":correction_id}),
    )?;
    assert_eq!(
        lab.event(field(&again, "id"))?["data"]["previous"],
        correction_id
    );
    assert_eq!(lab.count(task, "result.correction")?, 2);
    Ok(())
}

#[test]
fn unsupported_receipts_never_turn_a_self_report_into_a_verified_repair() -> Result<()> {
    for case in [
        "unknown",
        "failure",
        "arguments",
        "missing",
        "reused",
        "foreign",
        "expired",
        "overwritten",
        "superseded",
        "late",
        "changed",
        "claude",
    ] {
        let lab = Lab::new()?;
        let (producer, fixed, ve) = lab.fixture()?;
        let mut args = report();
        let mut data = json!({"provider":"claude","stage":"completed","item":{"type":"commandExecution",
            "tool_use_id":"复测命令","exitCode":null,"status":"completed","success":true,"isError":false,"stdout":"恢复=1\n新增=1\n"}});
        let mut worker = ve.clone();
        match case {
            "unknown" => data["item"]["success"] = Value::Null,
            "failure" => {
                data["item"]["exitCode"] = 2.into();
                args["verdict"] = "contradicted".into();
            }
            "arguments" => {
                data["item"]["command"] = "核对 恢复=1 新增=1".into();
                data["item"]["stdout"] = "没有完成测试".into();
            }
            "missing" => data["item"]["stdout"] = "新增=1\n".into(),
            "reused" => args["failure_observed"] = args["regression_observed"].clone(),
            "foreign" => worker["worker"] = producer["worker"].clone(),
            "expired" => worker["attempt_id"] = "上一次复测".into(),
            "overwritten" => {
                let saved = lab.artifact(field(&fixed, "artifact"))?;
                fs::write(field(&saved, "path"), "提交后改动了原件")?;
            }
            "superseded" => {
                lab.submit(&producer, "")?;
            }
            "late" => data["late"] = true.into(),
            "changed" => {
                lab.call(&producer,"e0_correction",json!({"artifact":fixed["artifact"],"text":"同一候选的反例","evidence":"忽略大小写"}))?;
            }
            "claude" => {}
            _ => unreachable!(),
        }
        let receipt = lab.receipt(&worker, data)?;
        let verdict = lab.call(&ve, "e0_verification_submit", args.clone())?;
        let event = lab.event(field(&verdict, "id"))?;
        let expected = match case {
            "claude" => "supported",
            "failure" => "contradicted",
            _ => "unknown",
        };
        assert_eq!(verdict["verdict"], expected, "{case}");
        assert_eq!(event["data"]["reported_verdict"], args["verdict"]);
        assert_eq!(
            verdict["stale"],
            matches!(case, "overwritten" | "superseded" | "changed"),
            "{case}"
        );
        if case == "failure" {
            assert_eq!(event["data"]["rejected_receipts"], json!([{"id":receipt}]));
            assert_eq!(event["data"]["receipts"], json!([]));
        }
        assert_eq!(
            lab.count(field(&producer, "id"), "correction.verified")?,
            i64::from(case == "claude"),
            "{case}"
        );
        assert_eq!(
            lab.artifact(field(&fixed, "artifact"))?["status"] == "已验证",
            case == "claude",
            "{case}"
        );
    }
    Ok(())
}

#[test]
fn allow_only_observed_native_success_and_keep_claude_unknowns_unknown() {
    let accepted = json!({"provider":"claude","stage":"completed","item":{"type":"commandExecution","tool_use_id":"命令",
        "status":"completed","exitCode":null,"success":true,"isError":false}});
    assert!(ensemble::receipt_success(&accepted));
    for (field, value) in [
        ("success", json!(false)),
        ("status", json!("inProgress")),
        ("tool_use_id", json!("")),
        ("exitCode", json!(1)),
        ("isError", json!(true)),
        ("interrupted", json!(true)),
        ("background", json!(true)),
        ("error", json!("取消")),
        ("success", Value::Null),
    ] {
        let mut invalid = accepted.clone();
        invalid["item"][field] = value;
        assert!(!ensemble::receipt_success(&invalid), "{field}");
    }
    for item in [
        json!({"type":"commandExecution","exitCode":null,"status":"completed","success":true}),
        json!({"type":"fileChange","status":"completed","success":true}),
        json!({"type":"mcpToolCall","server":"e0","status":"completed","result":{"ok":true}}),
        json!({"type":"mcpToolCall","tool":"mcp__e0__e0_record_read","status":"completed","result":{"ok":true}}),
        json!({"type":"mcpToolCall","status":"completed","result":{"isError":true}}),
        json!({"type":"webSearch","status":"completed"}),
    ] {
        assert!(!ensemble::receipt_success(
            &json!({"stage":"completed","item":item})
        ));
    }
    assert!(ensemble::receipt_success(
        &json!({"stage":"completed","item":{"type":"mcpToolCall",
        "server":"外部验证","status":"completed","result":{"content":[{"text":"实测结果"}]}}})
    ));
}

#[test]
fn preserve_human_categories_and_the_original_source_without_relabeling_new_work_as_a_mistake()
-> Result<()> {
    let lab = Lab::new()?;
    let job = lab.send(json!({"text":"按任务去重"}))?;
    let original = lab.submit(&job, "")?;
    let task = field(&job, "id");
    lab.finish(&job, "已交付")?;
    lab.finish(&lab.start(task, "review")?, "检查结束")?;
    for category in ["clarification", "new_requirement"] {
        let linked = lab.send(json!({"task_id":task,"text":"人类的补充","intent":category}))?;
        let mut args = json!({"task":task,"text":"人类新增的范围","evidence":"原委托没有这一项","category":"team_error"});
        assert!(lab.call(&linked, "e0_correction", args.clone()).is_err());
        args["category"] = category.into();
        let change = lab.call(&linked, "e0_correction", args)?;
        let link = lab.event(field(&change, "id"))?;
        assert_eq!(link["data"]["category"], category);
        assert_eq!(link["data"]["source"], job["source"]);
        assert_eq!(link["data"]["trigger"], linked["source"]);
        assert_eq!(lab.task(task)?["rev"], 1);
        assert_eq!(
            lab.artifact(field(&original, "artifact"))?["status"],
            "形成候选"
        );
        assert_eq!(lab.count(task, "task.reopened")?, 0);
        lab.finish(&linked, "已单独记录")?;
    }
    let now = lab.send(json!({"text":"核对当前判断"}))?;
    let plan = lab.call(&now, "e0_plan_submit", json!({"text":"原方案"}))?;
    let previous = field(&now, "id");
    let input = lab.store.write(|db| {
        ingress::send(
            db,
            &json!({"task_id":previous,"text":"遗漏了原条件","intent":"work"}),
        )
    })?;
    assert!(
        lab.call(
            &now,
            "e0_result_submit",
            json!({"text":"过时","evidence":"过时"})
        )
        .is_err()
    );
    let updated = lab.start(previous, "reconsider")?;
    assert!(field(&updated, "context").contains("unclassified"));
    let classified = lab.call(
        &updated,
        "e0_correction",
        json!({"text":"确实遗漏条件","evidence":"原消息可查","corrects":plan["id"]}),
    )?;
    let linked = lab.event(field(&classified, "id"))?;
    assert_eq!(linked["data"]["source"], now["source"]);
    assert_eq!(linked["data"]["trigger"], input["message_id"]);
    assert_eq!(linked["data"]["category"], "team_error");
    Ok(())
}

#[test]
fn stale_review_cannot_retarget_another_artifact_and_unknown_jobs_are_not_replayed() -> Result<()> {
    let lab = Lab::new()?;
    let first = lab.send(json!({"text":"检查首版"}))?;
    let task = field(&first, "id");
    let submission = lab.submit(&first, "")?;
    let review = lab.start(task, "review")?;
    let another = lab.submit(&first, "")?;
    assert!(
        lab.call(
            &review,
            "e0_correction",
            json!({"artifact":another["artifact"],"text":"不是这份","evidence":"无"})
        )
        .is_err()
    );
    let unknown = lab.send(json!({"text":"外部效果未知"}))?;
    let pending = lab.submit(&unknown, "")?;
    let unknown_id = field(&unknown, "id");
    lab.store
        .write(|db| queue::unknown(db, field(&unknown, "job_id"), "发出后失联"))?;
    let stopped = lab.send(json!({"text":"人类已经停止"}))?;
    lab.store
        .write(|db| e0d::control::stop(db, field(&stopped, "id"), "不再执行"))?;
    let failed = lab.send(json!({"text":"已确认失败"}))?;
    lab.store.write(|db| {
        db.execute(
            "UPDATE jobs SET state='failed',result='失败' WHERE id=?",
            [field(&failed, "job_id")],
        )?;
        queue::settle(db, field(&failed, "id"), field(&failed, "attempt_id"))?;
        Ok(())
    })?;
    let counter = lab.call(
        &review,
        "e0_correction",
        json!({"text":"原结果不成立","evidence":"复测有矛盾",
       "affected_tasks":[unknown_id,stopped["id"],failed["id"]]}),
    )?;
    assert_eq!(counter["corrects"], submission["id"]);
    assert_eq!(lab.task(unknown_id)?["state"], "unknown");
    assert_eq!(lab.task(field(&stopped, "id"))?["state"], "stopped");
    assert_eq!(lab.task(field(&failed, "id"))?["state"], "queued");
    assert_eq!(lab.count(unknown_id, "task.reopened")?, 0);
    let dispute=lab.call(&first,"e0_correction",json!({"task":unknown_id,"artifact":pending["artifact"],"text":"结果不明","evidence":"无成功回执"}))?;
    assert_eq!(dispute["task"], unknown_id);
    assert_eq!(lab.task(unknown_id)?["state"], "unknown");
    assert_eq!(lab.count(unknown_id, "task.reopened")?, 0);
    Ok(())
}

#[test]
fn submitting_a_successor_without_a_repair_cannot_bypass_the_original_counterexample() -> Result<()>
{
    let lab = Lab::new()?;
    let owner = lab.send(json!({"text":"核对去重"}))?;
    let first = lab.submit(&owner, "")?;
    let correction = lab.call(
        &owner,
        "e0_correction",
        json!({"text":"原实现漏掉新增","evidence":"新增为零"}),
    )?;
    assert_eq!(correction["corrects"], first["id"]);
    assert_eq!(correction["artifact"], first["artifact"]);
    fs::write(lab.work.join("区分.awk"), FIXED)?;
    let next = lab.submit(&owner, "")?;
    lab.call(
        &owner,
        "e0_verify_request",
        json!({"text":"只复测新版","artifact":next["artifact"]}),
    )?;
    let verifier = lab.start(field(&owner, "id"), "verify")?;
    lab.run(&verifier)?;
    let verdict = lab.call(&verifier, "e0_verification_submit", report())?;
    assert_eq!(verdict["verdict"], "unknown");
    assert_eq!(
        lab.artifact(field(&next, "artifact"))?["status"],
        "需要修正"
    );
    assert_eq!(lab.count(field(&owner, "id"), "correction.verified")?, 0);
    Ok(())
}

#[test]
fn unreadable_tree_keeps_the_repair_without_issuing_a_verification() -> Result<()> {
    let lab = Lab::new()?;
    let owner = lab.send(json!({"text":"核对新增记录"}))?;
    let first = lab.submit(&owner, "")?;
    let correction = lab.call(
        &owner,
        "e0_correction",
        json!({
            "artifact":first["artifact"], "text":"遗漏新决定", "evidence":"新增为零"
        }),
    )?;
    fs::write(lab.work.join("区分.awk"), FIXED)?;
    let _socket = std::os::unix::net::UnixListener::bind(lab.work.join("临时套接字"))?;
    let fixed = lab.submit(&owner, field(&correction, "id"))?;
    assert_eq!(fixed["verify"]["status"], "证据不足");
    assert_eq!(fixed["verify"]["reason"], "候选包含无法复核的文件类型");
    assert_eq!(
        lab.artifact(field(&fixed, "artifact"))?["supersedes"],
        first["artifact"]
    );
    let task = field(&owner, "id");
    assert_eq!(lab.count(task, "verification.requested")?, 0);
    assert_eq!(lab.count(task, "verification.unavailable")?, 1);
    Ok(())
}

#[test]
fn repeated_repairs_with_identical_bytes_only_close_the_latest_candidate() -> Result<()> {
    let lab = Lab::new()?;
    let (worker, first, ve) = lab.fixture()?;
    let correction = lab.event(field(&first, "repair"))?["data"]["correction"].clone();
    lab.run(&ve)?;
    let second = lab.submit(&worker, correction.as_str().unwrap())?;
    assert_eq!(
        lab.artifact(field(&second, "artifact"))?["supersedes"],
        first["artifact"]
    );
    let late = lab.call(&ve, "e0_verification_submit", report())?;
    assert_eq!(late["stale"], true);
    assert_eq!(late["verdict"], "unknown");
    let task = field(&worker, "id");
    assert_eq!(lab.count(task, "correction.verified")?, 0);
    lab.finish(&ve, "旧验证归档")?;
    let fresh = lab.start(task, "verify")?;
    lab.run(&fresh)?;
    assert_eq!(
        lab.call(&fresh, "e0_verification_submit", report())?["verdict"],
        "supported"
    );
    assert_eq!(lab.count(task, "correction.verified")?, 1);
    Ok(())
}
