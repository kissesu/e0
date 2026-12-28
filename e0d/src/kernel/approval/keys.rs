//! 恢复码只跨一次桌面响应。核对失败返回结构化拒绝，不能回滚计数与审计记录。
use super::*;
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier, password_hash::SaltString};
use rand_core::{OsRng, RngCore};
use zeroize::Zeroizing;

pub(super) fn current(db: &Connection) -> Result<Value> {
    one(
        db,
        "SELECT generation,public_key,retry_at FROM approval_key WHERE id=1",
        [],
    )
}

pub(super) fn start(db: &Connection, p: &Value) -> Result<Value> {
    let action = required(p, "action")?;
    let old = current(db)?;
    let new = required(p, "public_key")?;
    key(new)?;
    ensure!(old["public_key"] != new && !db.query_row("SELECT EXISTS(SELECT 1 FROM events WHERE kind='approval.key_changed' AND json_extract(data,'$.fingerprint')=?)",[sha(new)],|r|r.get::<_,bool>(0))?, "必须使用新生成的密钥");
    ensure!(
        matches!(action, "enroll" | "rotate" | "recover")
            && (action == "enroll") == field(&old, "public_key").is_empty(),
        "密钥状态有变化，请重新核对"
    );
    if action == "recover" && old["retry_at"].as_i64().unwrap_or(0) > now() {
        return refused(db, true);
    }
    let id = id("KEY");
    let nonce = random();
    db.execute("DELETE FROM key_challenges WHERE expires<=?", [now()])?;
    db.execute("INSERT INTO key_challenges(id,action,new_key,nonce,generation,expires) VALUES(?,?,?,?,?,?)",
        params![id,action,new,nonce,old["generation"].as_i64(),now()+300000])?;
    let payload = challenge(db, action, &id, &nonce, &sha(new))?;
    Ok(
        json!({"id":id,"payload":payload,"signer":if action=="rotate"{field(&old,"public_key")}else{new}}),
    )
}

fn refused(db: &Connection, limited: bool) -> Result<Value> {
    if !limited {
        db.execute("UPDATE approval_key SET failures=failures+1, retry_at=?+CASE WHEN failures<2 THEN 0 ELSE min(3600000,5000 << min(failures-2,10)) END WHERE id=1",[now()])?;
    }
    let retry = current(db)?["retry_at"].clone();
    event(
        db,
        "approval.recovery_failed",
        "",
        "human",
        json!({"limited":limited,"retry_at":retry}),
    )?;
    Ok(json!({"rejected":true,"limited":limited,"retry_at":retry}))
}

fn issue() -> Result<(String, String)> {
    let mut data = Zeroizing::new([0u8; 24]);
    OsRng.fill_bytes(data.as_mut());
    let code = data
        .chunks(4)
        .map(|chunk| chunk.iter().map(|b| format!("{b:02X}")).collect::<String>())
        .collect::<Vec<_>>()
        .join("-");
    let salt = SaltString::generate(&mut OsRng);
    let hash = Argon2::default()
        .hash_password(code.as_bytes(), &salt)
        .map_err(|_| anyhow::anyhow!("生成恢复凭据失败"))?
        .to_string();
    Ok((hash, code))
}

pub(super) fn complete(db: &Connection, p: &Value) -> Result<Value> {
    let id = required(p, "id")?;
    let old = current(db)?;
    let row = one(
        db,
        "SELECT * FROM key_challenges WHERE id=? AND generation=? AND expires>?",
        params![id, old["generation"].as_i64(), now()],
    )
    .context("换钥凭据已过期")?;
    let new = field(&row, "new_key");
    let action = field(&row, "action");
    let payload = challenge(db, action, id, field(&row, "nonce"), &sha(new))?;
    let signer = if action == "rotate" {
        field(&old, "public_key")
    } else {
        new
    };
    let signed = verify(signer, &payload, field(p, "signature"));
    if action == "recover" {
        db.execute("DELETE FROM key_challenges WHERE id=?", [id])?;
        if old["retry_at"].as_i64().unwrap_or(0) > now() {
            return refused(db, true);
        }
        let stored: String = db.query_row(
            "SELECT recovery_hash FROM approval_key WHERE id=1",
            [],
            |r| r.get(0),
        )?;
        let hash =
            PasswordHash::new(&stored).map_err(|_| anyhow::anyhow!("无法核对本机恢复凭据"))?;
        let input = field(p, "recovery_code");
        if signed.is_err()
            || input.len() > 128
            || Argon2::default()
                .verify_password(input.trim().as_bytes(), &hash)
                .is_err()
        {
            return refused(db, false);
        }
    } else {
        signed?;
    }
    let generation = old["generation"].as_i64().unwrap() + 1;
    let mut result = json!({"public_key":new,"generation":generation});
    db.execute(
        "UPDATE approval_key SET generation=?,public_key=?,failures=0,retry_at=0 WHERE id=1",
        params![generation, new],
    )?;
    if action != "rotate" {
        let (hash, code) = issue()?;
        db.execute("UPDATE approval_key SET recovery_hash=? WHERE id=1", [hash])?;
        result["recovery_code"] = Value::String(code);
    }
    db.execute("DELETE FROM key_challenges", [])?;
    let invalidated = if action == "recover" {
        db.execute("UPDATE decisions SET state='invalidated',rev=rev+1 WHERE state='pending' AND kind='proposal'",[])?;
        db.execute(
            "UPDATE proposals SET state='invalidated',resolved_at=? WHERE state='pending'",
            [now()],
        )?
    } else {
        for row in query(db, "SELECT id FROM proposals WHERE state='pending'", [])? {
            db.execute(
                "UPDATE proposals SET nonce=?,generation=? WHERE id=?",
                params![random(), generation, field(&row, "id")],
            )?;
        }
        0
    };
    let revoked = db.execute("DELETE FROM release_permits", [])?;
    if action == "recover" {
        result["invalidated"] = json!(invalidated);
        result["revoked"] = json!(revoked);
    }
    event(
        db,
        "approval.key_changed",
        "",
        "human",
        json!({"action":action,"generation":generation,"fingerprint":sha(new),"invalidated":invalidated}),
    )?;
    Ok(result)
}
