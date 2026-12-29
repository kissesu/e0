use super::transport::Server;
use anyhow::{Result, bail, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// 原生字段保留原值。中文说明描述工作方式，不把工具能力附加到某个档位上。
fn effort(id: &str) -> Value {
    let (label, description) = match id {
        "none" => ("不启用", "不额外安排推理"),
        "minimal" => ("极低", "用最少的推理快速作答"),
        "low" => ("低", "较轻的推理，优先响应速度"),
        "medium" => ("中", "平衡日常任务的速度与推理深度"),
        "high" => ("高", "为复杂问题增加推理深度"),
        "xhigh" => ("极高", "为复杂问题进行更深入的推理"),
        "max" => ("最大推理", "以最大推理深度处理高难度问题"),
        "ultra" => ("超强推理", "以最大推理深度处理复杂任务"),
        "persistent" => (
            "持续工作",
            "持续推进需要多轮尝试和验证的长期任务，属于工作方式",
        ),
        _ => ("原生选项", "当前客户端未提供已核对的中文说明"),
    };
    json!({"id":id,"label":label,"description":description})
}

pub(super) fn account(server: &mut Server) -> Result<Value> {
    let raw = server.rpc("account/read", json!({"refreshToken":false}))?;
    Ok(identity(&raw))
}

fn identity(raw: &Value) -> Value {
    let info = &raw["account"];
    let kind = info["type"].as_str().unwrap_or("");
    let id = raw["userId"]
        .as_str()
        .or_else(|| info["email"].as_str())
        .unwrap_or_default();
    let workspace = raw["workspaceRouting"]["chatgptAccountId"]
        .as_str()
        .unwrap_or_default();
    let identity = if kind == "chatgpt" && !id.is_empty() {
        Some(format!(
            "{:x}",
            Sha256::digest(format!("{kind}\0{id}\0{workspace}").as_bytes())
        ))
    } else {
        None
    };
    json!({"type":kind,"logged_in":identity.is_some(),"identity":identity,"plan":info["planType"]})
}

pub(super) fn snapshot(data: &Value) -> Value {
    let lim = data["rateLimitsByLimitId"]
        .get("codex")
        .unwrap_or(&data["rateLimits"]);
    let mut limits =
        json!({"ordinary":data["ordinaryUsageAllowed"],"spend_control":lim["spendControlReached"]});
    for key in ["primary", "secondary"] {
        let part = &lim[key];
        if part.is_object() {
            limits[key] = json!({"usedPercent":part["usedPercent"],"resetsAt":part["resetsAt"],"windowDurationMins":part["windowDurationMins"]});
        }
    }
    if let Some(id) = lim["limitId"].as_str() {
        limits["limitId"] = json!(id);
    }
    limits
}

pub(super) fn catalog(server: &mut Server, require_quota: bool) -> Result<Value> {
    let replies = server.batch([
        ("account/read", json!({"refreshToken":false})),
        ("account/rateLimits/read", json!({})),
        ("model/list", json!({"cursor":null,"includeHidden":false})),
    ])?;
    let mut replies = replies.into_iter();
    let identity = identity(&replies.next().unwrap()?);
    let quota = replies.next().unwrap();
    // 只读展示保留已核对的登录和模型，成员开工仍须拿到现场额度。
    let quota_failed = identity["logged_in"] == true && quota.is_err();
    let limits = match quota {
        _ if identity["logged_in"] != true => Value::Null,
        Ok(data) => snapshot(&data),
        Err(error) if require_quota => return Err(error),
        Err(_) => Value::Null,
    };
    let mut page = replies.next().unwrap()?;
    let mut models = vec![];
    let mut seen = std::collections::HashSet::new();
    loop {
        for m in page["data"].as_array().into_iter().flatten() {
            if m["hidden"] == true {
                continue;
            }
            let Some(id) = m["model"].as_str().or_else(|| m["id"].as_str()) else {
                continue;
            };
            let options: Vec<_> = m["supportedReasoningEfforts"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|opt| opt["reasoningEffort"].as_str())
                .map(effort)
                .collect();
            models.push(json!({
                "id":id,"name":m["displayName"].as_str().unwrap_or(id),
                "default":m["isDefault"]==true,"default_effort":m["defaultReasoningEffort"],
                "inputs":m["inputModalities"],"efforts":options
            }));
        }
        let Some(next) = page["nextCursor"].as_str().filter(|s| !s.is_empty()) else {
            break;
        };
        ensure!(seen.insert(next.to_owned()), "Codex 模型目录游标重复");
        page = server.rpc("model/list", json!({"cursor":next,"includeHidden":false}))?;
    }
    Ok(
        json!({"provider":"codex","available":true,"account":identity,"limits":limits,"quota_failed":quota_failed,"models":models}),
    )
}

pub(super) fn select<'a>(catalog: &'a Value, model: &str, effort: &str) -> Result<&'a Value> {
    let auto = model.is_empty() || model == "auto";
    let Some(selected) = catalog["models"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|m| {
            if auto {
                m["default"] == true
            } else {
                m["id"] == model
            }
        })
    else {
        bail!("Codex 已选模型不可用，请在成员与配置中重新选择")
    };
    ensure!(
        effort.is_empty()
            || selected["efforts"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|e| e["id"] == effort),
        "所选 Codex 模型不支持已保存的思考深度"
    );
    Ok(selected)
}

pub(super) fn exhausted(limits: &Value) -> bool {
    limits["ordinary"] == false
        || limits["spend_control"] == true
        || ["primary", "secondary"].iter().any(|k| {
            limits[k]["usedPercent"]
                .as_f64()
                .is_some_and(|n| n >= 100.0)
        })
}

#[test]
fn codex_snapshot_uses_both_windows_from_the_subscription() {
    let limits = snapshot(&json!({
        "rateLimits":{"limitId":"other","primary":{"usedPercent":99}},
        "rateLimitsByLimitId":{"codex":{"limitId":"codex",
            "primary":{"usedPercent":13,"windowDurationMins":300},
            "secondary":{"usedPercent":45,"windowDurationMins":10080}}}
    }));
    assert_eq!(limits["primary"]["usedPercent"], 13);
    assert_eq!(limits["secondary"]["usedPercent"], 45);
}
