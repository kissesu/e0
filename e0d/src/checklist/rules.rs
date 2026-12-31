//! 规则只看宿主从基线到交回提交算出的路径。没有把握选出具名用例时交给合并队列。
use super::*;
use std::collections::BTreeMap;

fn ui(file: &str) -> (&'static str, &'static str) {
    match file {
        "chat" | "activity" | "turns" | "turn-feed" | "talk-layout" => (
            "renderer",
            "消息重试沿用请求号，引用原任务、流式显示与定向停止",
        ),
        "model" => (
            "workspace",
            "模型页签重开后各自保留上次保存的选择，只有最后保存的客户端生效",
        ),
        "improvement" => ("renderer", "改进 e0 只列一份环境阻塞，问题卡给出恢复操作"),
        "goals" | "establish" => (
            "renderer",
            "新目标直接建立并携带原话、名称与附件，失败重试不会重复建立",
        ),
        "canvas" => (
            "cards",
            "流程画布在四种窗口完整显示四群、十步和宿主进度，清单在右侧打开",
        ),
        "checklist" => (
            "cards",
            "清单逐项增删和确认同类规则，取消不落库，返回保留左栏",
        ),
        "cards" | "scene" | "members" | "groups" | "drawer" => (
            "cards",
            "核心群配置保留账号状态、主动核对与选型，成员入口可以逐层返回",
        ),
        "palette" | "search" => (
            "renderer",
            "工作区搜索以唯一加载行加未加载消息计数，翻页后八十二条不变",
        ),
        "resources" | "monitor-shell" | "observation" | "weekly" => (
            "monitor-renderer",
            "工作周报汇总原始委托，标出超过同类两倍的用时并能回查任务",
        ),
        "monitor" | "network" | "net-parts" | "graph" | "far" | "mesh" | "kit" => (
            "monitor-renderer",
            "团队默认列出群与成员，可检索并进入详情，关系图按需打开",
        ),
        "story" | "timeline" => (
            "monitor-renderer",
            "任务故事线只采用任务级结果，忽略工作失败、复测和纠正",
        ),
        "observe-search" => (
            "monitor-renderer",
            "观测搜索覆盖成员、实际成果、能力和问题，用编号查找后按原目标打开",
        ),
        "meter" | "spend" => (
            "monitor-renderer",
            "订阅用量按单价折算，按模型区分缺价与缺报，展开只显示单价和明细，不按使用者区分",
        ),
        "research" | "studies" => (
            "research-ui",
            "三版结果逐项对应锁定条件，显示共同完成、缺报和未翻转的误报，按回执查看安全原文",
        ),
        "phone" => (
            "phone",
            "手机与 Mac 配对、通行密钥、签名、实时动态、断线补读与撤销",
        ),
        _ => (
            "renderer",
            "按钮按用途着色，个人外观、选中项、目标跳转与顶栏符合第 33 条",
        ),
    }
}

fn rust(path: &str) -> Option<(&'static str, &'static str)> {
    Some(match path {
        "e0d/src/checklist.rs" | "e0d/src/checklist/review.rs" => (
            "lib",
            "checklist::tests::three_passed_reviews_deliver_once_without_waking_coordinator",
        ),
        "e0d/src/checklist/ledger.rs" => (
            "lib",
            "checklist::tests::ledger_follows_all_children_attempts_and_the_first_formal_answer",
        ),
        "e0d/src/problems.rs" | "e0d/src/problems.sql" => (
            "lib",
            "problems::tests::only_two_distinct_flows_with_the_same_error_in_a_day_open_an_issue",
        ),
        "e0d/src/checklist/check.rs" | "e0d/src/checklist/rules.rs" => (
            "lib",
            "checklist::tests::renderer_rules_use_the_final_diff_and_expire_when_the_candidate_changes",
        ),
        "e0d/src/checklist/preflight.rs" => (
            "lib",
            "checklist::tests::blocked_environment_suspends_work_and_recovers_once",
        ),
        "e0d/src/kernel/merge.rs" => (
            "lib",
            "checklist::tests::merge_queue_bisects_one_bad_candidate_and_publishes_the_other_two_once",
        ),
        "e0d/src/kernel/merge/release.rs" | "e0d/src/kernel/versions.rs" => (
            "lib",
            "checklist::tests::one_release_per_merged_commit_requires_matching_running_manifest",
        ),
        "e0d/src/ensemble/verification.rs" | "e0d/src/environment.rs" => (
            "ensemble",
            "verification_binds_the_replay_to_the_immutable_candidate_and_current_tree",
        ),
        "e0d/src/queue.rs" | "e0d/src/runtime.rs" => (
            "recovery",
            "crash_after_dispatch_never_repeats_the_effect_or_receipt",
        ),
        "e0d/src/view/canvas.rs" => (
            "lib",
            "checklist::tests::canvas_uses_the_original_message_open_checks_and_todays_completed_work",
        ),
        "e0d/src/view.rs" => (
            "view",
            "distinguish_claim_progress_and_receipts_without_leaking_model_context",
        ),
        _ => return None,
    })
}

pub(super) fn generate(db: &Connection, list: &str, files: &[&str]) -> Result<()> {
    db.execute(
        "DELETE FROM work_items WHERE list_id=? AND (kind='full' OR kind='host' AND owner='host')",
        [list],
    )?;
    apply(db, list, "code", files)?;
    let mut checks = BTreeMap::new();
    let mut uncovered = Vec::new();
    for &path in files {
        let ui_file = ui_name(path);
        if let Some(name) = ui_file {
            let (target, case) = ui(name);
            checks.insert(json!({"kind":"types"}).to_string(), "改了界面代码");
            checks.insert(
                json!({"kind":"desktop","target":format!("{target}.test.ts"),"case":case})
                    .to_string(),
                "改了界面代码",
            );
        } else if let Some((target, case)) = rust(path) {
            checks.insert(
                json!({"kind":"rust","target":target,"case":case}).to_string(),
                "改了宿主代码",
            );
        } else if !path.ends_with(".md") && !path.ends_with(".txt") {
            // 纯文档由提交差异检查和独立验证覆盖。
            uncovered.push(path);
        }
    }
    for (spec, reason) in checks {
        let title = check::title(&parsed(&spec));
        db.execute(
            "INSERT INTO work_items(id,list_id,section,kind,title,reason,resource,owner,created_at)
            VALUES(?,?,'check','host',?,?,?,'host',?)
            ON CONFLICT DO UPDATE SET owner='host',reason=excluded.reason",
            params![id("WI"), list, title, reason, spec, now()],
        )?;
    }
    if !uncovered.is_empty() {
        add(
            db,
            list,
            "check",
            "full",
            "全量测试",
            &format!("检查规则未覆盖 {}，合并前跑一次", uncovered.join("、")),
        )?;
    }
    Ok(())
}

fn ui_name(path: &str) -> Option<&str> {
    let file = Path::new(path);
    if path.starts_with("desktop/src/renderer/")
        && matches!(
            file.extension().and_then(|s| s.to_str()),
            Some("tsx" | "ts" | "css")
        )
    {
        file.file_stem().and_then(|s| s.to_str())
    } else {
        path.starts_with("desktop/src/phone/").then_some("phone")
    }
}

fn categories(mode: &str, files: &[&str]) -> Vec<&'static str> {
    if mode == "material" {
        return vec!["material"];
    }
    let mut kinds = vec![];
    if files.iter().any(|p| ui_name(p).is_some()) {
        kinds.push("ui");
    }
    if files
        .iter()
        .any(|p| p.starts_with("e0d/src/") && p.ends_with(".rs"))
    {
        kinds.push("host");
    }
    kinds.push("code");
    kinds
}

fn reason(category: &str) -> &'static str {
    match category {
        "ui" => "改了界面代码",
        "host" => "改了宿主代码",
        "material" => "交付资料",
        _ => "改代码都要",
    }
}

pub(super) fn editable(list: &Value) -> bool {
    matches!(field(list, "mode"), "code" | "fix" | "material")
        && matches!(field(list, "state"), "running" | "queued" | "waiting")
        && matches!(field(&list["merge"], "stage"), "" | "queued")
}

pub(super) fn preview(db: &Connection, list: &Value) -> Result<Value> {
    let files: Vec<_> = list["files"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let category = categories(field(list, "mode"), &files)[0];
    let scope = match category {
        "ui" => "改动 desktop/src/renderer 下的 TS、TSX、CSS 文件，或 desktop/src/phone 下的文件",
        "host" => "改动 e0d/src 下的 Rust 文件",
        "material" => "只交付资料、不改代码的工作",
        _ => "所有改代码的工作，包括界面和宿主",
    };
    let checks = query(
        db,
        "SELECT title FROM work_items WHERE list_id=? AND section='check' AND owner<>'human'
        AND kind<>'review' UNION SELECT title FROM work_rules WHERE category=? ORDER BY title",
        params![field(list, "task_id"), category],
    )?;
    Ok(
        json!({"category":category,"scope":scope,"checks":checks.iter().map(|r|field(r,"title")).collect::<Vec<_>>()}),
    )
}

pub(super) fn apply(db: &Connection, list: &str, mode: &str, files: &[&str]) -> Result<()> {
    let kinds = categories(mode, files);
    // 本次手加的检查一直保留，其他委托才随最终改动范围增删。
    db.execute("DELETE FROM work_items WHERE list_id=?1 AND kind='custom' AND owner='rule'
        AND resource NOT IN (SELECT id FROM work_rules WHERE origin=?1 OR category IN (SELECT value FROM json_each(?2)))",
        params![list,json!(kinds).to_string()])?;
    for category in kinds {
        for rule in query(
            db,
            "SELECT id,title FROM work_rules WHERE category=? ORDER BY rowid",
            [category],
        )? {
            db.execute("INSERT INTO work_items(id,list_id,section,kind,title,reason,resource,owner,created_at)
                SELECT ?1,?2,'check','custom',?3,?4,?5,'rule',?6 WHERE NOT EXISTS(
                    SELECT 1 FROM work_items WHERE list_id=?2 AND kind='custom' AND title=?3)",
                params![id("WI"),list,field(&rule,"title"),reason(category),field(&rule,"id"),now()])?;
        }
    }
    Ok(())
}

pub(crate) fn edit(db: &Connection, task: &str, input: &Value) -> Result<Value> {
    let list = view(db, task)?;
    ensure!(
        list["task_id"] == task && editable(&list),
        "只能修改还在办理、尚未推送的工作清单"
    );
    control::check_rev(input, list["rev"].as_i64().unwrap())?;
    let action = field(input, "action");
    let mut job = None;
    let item = if action == "check_add" {
        let title = required(input, "title")?.trim();
        ensure!(
            !title.is_empty()
                && title.chars().count() <= 200
                && !title.chars().any(char::is_control),
            "检查名称应为 1 至 200 个字，不能换行"
        );
        ensure!(!db.query_row("SELECT EXISTS(SELECT 1 FROM work_items WHERE list_id=? AND section='check' AND title=?)",params![task,title],|r|r.get::<_,bool>(0))?,"清单里已有这项检查");
        let key = id("WI");
        db.execute(
            "INSERT INTO work_items(id,list_id,section,kind,title,reason,owner,resource,created_at)
            VALUES(?1,?2,'check','custom',?3,'独立验证者逐项实测','human',?1,?4)",
            params![key, task, title, now()],
        )?;
        db.execute(
            "UPDATE work_items SET proof='',completed_at=NULL WHERE list_id=? AND kind='checks'",
            [task],
        )?;
        if list["merge"]["stage"] == "queued" {
            crate::kernel::merge::withdraw(db, task)?;
            job = Some(super::review::supplement(
                db,
                task,
                field(&list, "goal_id"),
            )?);
        }
        key
    } else {
        let key = required(input, "item_id")?;
        let item=one(db,"SELECT title FROM work_items WHERE id=? AND list_id=? AND kind='custom' AND owner='human'",params![key,task])
            .context("只能操作这件事单独加的检查")?;
        if action == "check_remove" {
            db.execute("DELETE FROM work_items WHERE id=?", [key])?;
            checks(db, task)?;
            if !db.query_row("SELECT EXISTS(SELECT 1 FROM work_items WHERE list_id=? AND kind='custom' AND completed_at IS NULL)",[task],|r|r.get::<_,bool>(0))?{
                db.execute("UPDATE jobs SET state='stopped' WHERE task_id=?1 AND state='queued' AND id IN
                   (SELECT json_extract(data,'$.job_id') FROM events WHERE task_id=?1 AND kind='check_add')",[task])?;
                crate::kernel::merge::admit(db,task)?;
            }
        } else {
            ensure!(
                input["preview"] == list["rule"],
                "适用范围或已有检查已变更，请重新核对"
            );
            let category = field(&list["rule"], "category");
            let rule = id("WR");
            ensure!(
                db.execute(
                    "INSERT OR IGNORE INTO work_rules VALUES(?,?,?,?,?)",
                    params![rule, category, field(&item, "title"), task, now()]
                )? == 1,
                "同类改动已有这条规则"
            );
            db.execute(
                "UPDATE work_items SET owner='rule',resource=?,reason=? WHERE id=?",
                params![rule, reason(category), key],
            )?;
        }
        key.to_owned()
    };
    event(
        db,
        action,
        task,
        "human",
        json!({"item_id":item,"job_id":job,"title":input["title"],"preview":input["preview"]}),
    )?;
    Ok(json!({"id":item}))
}
