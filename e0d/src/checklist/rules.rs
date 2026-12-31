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
        "cards" | "canvas" | "canvas-detail" | "scene" | "members" | "groups" | "drawer" => (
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
        "story" | "timeline" | "waterfall" => (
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
    let mut checks = BTreeMap::new();
    let mut uncovered = Vec::new();
    for &path in files {
        let file = Path::new(path);
        let ui_file = if path.starts_with("desktop/src/renderer/")
            && matches!(
                file.extension().and_then(|s| s.to_str()),
                Some("tsx" | "ts" | "css")
            ) {
            file.file_stem().and_then(|s| s.to_str())
        } else if path.starts_with("desktop/src/phone/") {
            Some("phone")
        } else {
            None
        };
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
