// 仅集成测试在临时库植入软件公钥，签名按协议独立编码，验签仍走宿主。
use anyhow::Result;
use base64::{Engine, engine::general_purpose::STANDARD};
use e0d::db::{field, one};
use p256::ecdsa::{Signature, SigningKey, signature::Signer};
use rand_core::OsRng;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::sync::LazyLock;

static KEY: LazyLock<SigningKey> = LazyLock::new(|| SigningKey::random(&mut OsRng));

pub fn seed(db: &Connection) -> Result<()> {
    let public = STANDARD.encode(KEY.verifying_key().to_encoded_point(false).as_bytes());
    db.execute(
        "UPDATE approval_key SET generation=1,public_key=? WHERE generation=0",
        [public],
    )?;
    Ok(())
}

pub fn sign(db: &Connection, p: &Value) -> Result<Value> {
    let info = one(
        db,
        "SELECT s.dataset,r.id,r.generation,r.digest,r.nonce FROM settings s CROSS JOIN proposals r WHERE r.id=? AND r.state='pending'",
        [field(p, "id")],
    )?;
    let body = json!([
        "e0.approval.v1",
        info["dataset"],
        info["generation"],
        "approve",
        info["id"],
        info["nonce"],
        info["digest"]
    ]);
    let signature: Signature = KEY.sign(body.to_string().as_bytes());
    Ok(json!({"id":p["id"],"digest":p["digest"],"signature":STANDARD.encode(signature.to_bytes())}))
}
