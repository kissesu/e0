//! 只有宿主解释改动和执行写入。桌面拿到的是同一份差异、一次性挑战和公开身份。
use crate::{control, db::*, ensemble, native::Runtimes};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use p256::ecdsa::{Signature, VerifyingKey, signature::Verifier};
use rand_core::{OsRng, RngCore};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::path::Path;

mod keys;
mod policy;
pub(crate) use policy::{check_release, has_permit, kernel, permit};
#[cfg(test)]
pub(crate) mod tests;

fn random() -> String {
    let mut data = [0; 32];
    OsRng.fill_bytes(&mut data);
    STANDARD.encode(data)
}

fn key(raw: &str) -> Result<VerifyingKey> {
    let bytes = STANDARD.decode(raw).context("公钥编码无效")?;
    ensure!(
        bytes.len() == 65 && bytes[0] == 4 && STANDARD.encode(&bytes) == raw,
        "需要 P-256 非压缩公钥"
    );
    VerifyingKey::from_sec1_bytes(&bytes).map_err(|_| anyhow::anyhow!("P-256 公钥无效"))
}

pub(super) fn verify(public: &str, payload: &str, signature: &str) -> Result<()> {
    let public = key(public)?;
    let sig = Signature::from_slice(&STANDARD.decode(signature).context("签名编码无效")?)
        .map_err(|_| anyhow::anyhow!("签名格式不正确"))?;
    public
        .verify(&STANDARD.decode(payload)?, &sig)
        .map_err(|_| anyhow::anyhow!("本机签名未通过核对"))
}

fn challenge(db: &Connection, action: &str, id: &str, nonce: &str, digest: &str) -> Result<String> {
    let (dataset, generation): (String, i64) = db.query_row(
        "SELECT s.dataset,k.generation FROM settings s CROSS JOIN approval_key k",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    Ok(STANDARD.encode(serde_json::to_vec(&(
        "e0.approval.v1",
        dataset,
        generation,
        action,
        id,
        nonce,
        digest,
    ))?))
}

fn digest(kind: &str, author: &str, reason: &str, change: &Value) -> Result<String> {
    Ok(sha(serde_json::to_vec(&(kind, author, reason, change))?))
}

fn propose(
    db: &Connection,
    kind: &str,
    author: &str,
    reason: &str,
    change: Value,
) -> Result<Value> {
    ensure!(
        !reason.trim().is_empty() && reason.len() <= 4096,
        "需要写明变更理由"
    );
    let digest = digest(kind, author, reason, &change)?;
    if let Some(existing) = query(
        db,
        "SELECT id FROM proposals WHERE digest=? AND state='pending'",
        [&digest],
    )?
    .pop()
    {
        return Ok(json!({"pending":true,"id":existing["id"],"digest":digest}));
    }
    let id = id("PR");
    db.execute(
        "INSERT INTO proposals(id,kind,author,reason,change,digest,nonce,generation,created_at)
        SELECT ?,?,?,?,?,?,?,generation,? FROM approval_key",
        params![
            id,
            kind,
            author,
            reason,
            change.to_string(),
            digest,
            random(),
            now()
        ],
    )?;
    event(
        db,
        "approval.proposed",
        "",
        author,
        json!({"proposal_id":id,"kind":kind,"digest":digest}),
    )?;
    Ok(json!({"pending":true,"id":id,"digest":digest}))
}

pub(super) fn detail(db: &Connection, id: &str) -> Result<Value> {
    let mut row = one(
        db,
        "SELECT id,kind,author,reason,change,digest,nonce,generation,created_at FROM proposals
        WHERE id=? AND state='pending' AND generation=(SELECT generation FROM approval_key)",
        [id],
    )
    .context("提议已处理或已失效")?;
    let change: Value = serde_json::from_str(field(&row, "change"))?;
    let hash = digest(
        field(&row, "kind"),
        field(&row, "author"),
        field(&row, "reason"),
        &change,
    )?;
    ensure!(hash == row["digest"], "提议内容已改变");
    row["change"] = change;
    row["payload"] = challenge(db, "approve", id, field(&row, "nonce"), &hash)?.into();
    row["public_key"] = keys::current(db)?["public_key"].take();
    Ok(row)
}

pub(crate) fn summary(db: &Connection) -> Result<Value> {
    let pending = query(
        db,
        "SELECT id,kind,author,reason,digest,created_at,coalesce(json_extract(change,'$.goal_id'),'') goal_id,
          json_extract(change,'$.decision.id') decision_id FROM proposals WHERE state='pending' ORDER BY rowid",
        [],
    )?;
    let history = query(
        db,
        "SELECT id,kind,author,reason,digest,created_at,state,resolved_at,json_extract(change,'$.decision.id') decision_id,
        (SELECT device_name FROM phone_approvals WHERE proposal_id=proposals.id) AS confirmed_by,
        coalesce(json_extract(change,'$.goal_id'),'') goal_id FROM proposals
        WHERE state<>'pending' ORDER BY resolved_at DESC LIMIT 100",
        [],
    )?;
    let key = keys::current(db)?;
    let config = query(db, "SELECT kind,rev,body FROM approval_policy", [])?;
    let mut settings = json!({});
    for item in config {
        settings[field(&item, "kind")] =
            json!({"rev":item["rev"],"value":parsed(field(&item,"body"))});
    }
    Ok(json!({"key":key,"pending":pending,"history":history,"policies":settings}))
}

/// 核对签名并执行一次提议，调用者在写事务中处理失败。
pub fn approve(db: &Connection, root: &Path, p: &Value) -> Result<Value> {
    let id = required(p, "id")?;
    ensure!(
        p.as_object().is_some_and(|o| o.len() == 3),
        "批准只能引用原提议，不能附带改动"
    );
    let row = detail(db, id)?;
    ensure!(row["digest"] == p["digest"], "提议内容与桌面展示不一致");
    verify(
        required(&row, "public_key")?,
        field(&row, "payload"),
        required(p, "signature")?,
    )?;
    apply_signed(db, root, &row, None)
}

// 两个入口各自验签，依据复核、应用、记账和一次性消费提议只走同一事务。
pub(super) fn apply_signed(
    db: &Connection,
    root: &Path,
    row: &Value,
    phone: Option<(&str, &str)>,
) -> Result<Value> {
    let id = required(row, "id")?;
    ensure!(
        db.execute(
            "UPDATE proposals SET state='applied',resolved_at=? WHERE id=? AND state='pending'",
            params![now(), id]
        )? == 1,
        "提议已失效"
    );
    let change = &row["change"];
    let result = match field(row, "kind") {
        "grant" => {
            let input = &change["input"];
            ensure!(
                control_change(db, root, input)?.as_ref() == Some(change),
                "授权依据已变化，请重新提议"
            );
            control::execute(db, root, input)?
        }
        "core_config" => {
            let member = field(change, "member_id");
            let result = ensemble::confirmed_config(
                db,
                root,
                member,
                required(change, "rev")?,
                required(change, "after")?,
                field(row, "author"),
            )?;
            ensure!(result["conflict"] != true, "核心群配置已改变，请重新提议");
            json!({"rev":result["rev"]})
        }
        kind => policy::apply(db, root, kind, change, id)?,
    };
    let mut evidence = json!({"proposal_id":id,"kind":row["kind"],"digest":row["digest"],"generation":row["generation"],"method":"Touch ID"});
    if let Some((device, name)) = phone {
        db.execute(
            "INSERT INTO phone_approvals(proposal_id,device_name) VALUES(?,?)",
            params![id, name],
        )?;
        evidence["device_id"] = json!(device);
        evidence["device_name"] = json!(name);
        evidence["method"] = json!("WebAuthn");
    }
    event(db, "approval.applied", "", "human", evidence)?;
    Ok(json!({"id":id,"applied":true,"result":result}))
}

fn widens(before: &Value, after: &Value) -> bool {
    after["roots"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .any(|path| {
            !before["roots"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .any(|prior| Path::new(path).starts_with(prior))
        })
}

// 直接改授权和批准一张含授权的决定卡使用同一路径，覆盖后的最终范围才是待签内容。
fn control_change(db: &Connection, root: &Path, input: &Value) -> Result<Option<Value>> {
    let id = field(input, "id");
    let mut card = Value::Null;
    let goal = match field(input, "action") {
        "grant" => id,
        "approve" => {
            let decision = one(
                db,
                "SELECT * FROM decisions WHERE id=? AND state='pending' AND kind='proposal'",
                [id],
            )?;
            control::check_rev(input, decision["rev"].as_i64().unwrap())?;
            card = decision;
            let data = parsed(field(&card, "card"));
            card["card"] = data;
            let special = if card["card"]["watch"].is_object() {
                "watch"
            } else {
                "share_ability"
            };
            if card["card"][special].is_object() {
                ensure!(
                    input["goal"].is_null() && input["grant"].is_null(),
                    "不能同时变更其他目标或授权"
                );
                let command = json!({"action":"approve","id":id,"rev":input["rev"]});
                return Ok(Some(
                    json!({"goal_id":card["goal_id"],"rev":card["goal_rev"],
                    "before":if special=="watch"{"未开启持续读取"}else{"仅当前目标可读"},"after":card["card"][special],
                    "decision":card,"input":command}),
                ));
            }
            if !card["card"]["grant"].is_object() && !input["grant"].is_object() {
                return Ok(None);
            }
            field(&card, "goal_id")
        }
        _ => return Ok(None),
    };
    let rev: i64 = if goal.is_empty() {
        db.query_row("SELECT default_rev FROM settings", [], |r| r.get(0))?
    } else {
        db.query_row(
            "SELECT rev FROM goals WHERE id=? AND state NOT IN ('terminated','done')",
            [goal],
            |r| r.get(0),
        )?
    };
    if card.is_null() {
        control::check_rev(input, rev)?;
    } else {
        ensure!(card["goal_rev"] == rev, "提议依据已变更，请重新核对");
    }
    let before = control::grants(db, goal)?;
    let raw = if input["grant"].is_object() {
        &input["grant"]
    } else {
        &card["card"]["grant"]
    };
    let after = control::check_scope(root, raw)?;
    let runtimes = Runtimes::for_goal(goal, &after)?;
    if goal == "e0-self" {
        ensure!(after["roots"] == json!([]), "请在自我改进中指定工作副本");
    }
    if !widens(&before, &after) && !runtimes.expands(Runtimes::read(&before)?) {
        return Ok(None);
    }
    let mut command = json!({"action":input["action"],"id":id,"rev":input["rev"],"grant":after});
    if let Some(text) = input["goal"].as_str() {
        command["goal"] = json!(text);
    }
    Ok(Some(
        json!({"goal_id":goal,"rev":rev,"before":before,"after":after,"decision":card,"input":command}),
    ))
}

pub(crate) fn control_request(db: &Connection, root: &Path, p: &Value) -> Result<Option<Value>> {
    let Some(change) = control_change(db, root, p)? else {
        return Ok(None);
    };
    let old = Runtimes::read(&change["before"])?;
    let new = Runtimes::read(&change["after"])?;
    let added = Runtimes {
        ios_simulator: new.ios_simulator && !old.ios_simulator,
        docker: new.docker && !old.docker,
    };
    let reason = if added != Default::default() {
        format!("开启运行环境：{}", added.label())
    } else if p["action"] == "approve" {
        format!("执行{}的决定并扩大当前授权", crate::db::person(db)?)
    } else {
        "扩大当前授权范围".into()
    };
    Ok(Some(propose(db, "grant", "human", &reason, change)?))
}

pub(crate) fn core_config(
    db: &Connection,
    root: &Path,
    author: &str,
    member: &str,
    rev: &str,
    text: &str,
    reason: &str,
) -> Result<Value> {
    let current = ensemble::read_config(db, root, member)?;
    ensure!(current["rev"] == rev, "核心群配置修订已变更");
    propose(
        db,
        "core_config",
        author,
        reason,
        json!({"member_id":member,"rev":rev,"path":if member.is_empty(){"GROUP.md".into()}else{format!("members/{member}/AGENT.md")},"before":current["text"],"after":text}),
    )
}

pub(crate) fn request(db: &Connection, root: &Path, method: &str, p: &Value) -> Result<Value> {
    match method {
        "approval.status" => summary(db),
        "approval.detail" => detail(db, required(p, "id")?),
        "approval.key_start" => keys::start(db, p),
        "approval.key_finish" => keys::complete(db, p),
        "approval.confirm" => approve(db, root, p),
        "approval.reject" => {
            let id = required(p, "id")?;
            ensure!(db.execute("UPDATE proposals SET state='rejected',resolved_at=? WHERE id=? AND state='pending'",params![now(),id])?==1,"提议已处理");
            event(
                db,
                "approval.rejected",
                "",
                "human",
                json!({"proposal_id":id}),
            )?;
            Ok(json!({"rejected":true}))
        }
        "approval.propose" => policy::request(db, root, p, "human"),
        _ => bail!("未知的确认操作"),
    }
}
