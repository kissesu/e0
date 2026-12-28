use super::*;
use p256::ecdsa::{SigningKey, signature::Signer};
use std::fs;

fn public(key: &SigningKey) -> String {
    STANDARD.encode(key.verifying_key().to_encoded_point(false).as_bytes())
}
fn sign(key: &SigningKey, row: &Value) -> Value {
    let bytes = STANDARD.decode(field(row, "payload")).unwrap();
    let sig: Signature = key.sign(&bytes);
    json!({"id":row["id"],"digest":row["digest"],"signature":STANDARD.encode(sig.to_bytes())})
}
fn change_key(
    db: &Connection,
    op: &str,
    new: &SigningKey,
    signer: &SigningKey,
    code: &str,
) -> Result<Value> {
    let start = keys::start(db, &json!({"action":op,"public_key":public(new)}))?;
    if start["rejected"] == true {
        return Ok(start);
    }
    let mut finish = sign(signer, &start);
    finish["recovery_code"] = json!(code);
    keys::complete(db, &finish)
}
fn lab() -> Result<(tempfile::TempDir, Store)> {
    let dir = tempfile::tempdir()?;
    let s = Store::create(&dir.path().join("data"))?;
    s.write(|db| ensemble::init(db, &s.root))?;
    Ok((dir, s))
}
fn grant(db: &Connection, root: &Path) -> Result<Value> {
    control::apply(
        db,
        root,
        &json!({"id":"","action":"grant","rev":1,"grant":{"network":true,"roots":[],"overage":false}}),
    )
}
fn pending(db: &Connection, root: &Path) -> Result<Vec<Value>> {
    let info = ensemble::read_config(db, root, "")?;
    let config = core_config(
        db,
        root,
        "co-1",
        "",
        field(&info, "rev"),
        &format!("{}\n按证据交接。", field(&info, "text")),
        "修订交接要求",
    )?;
    let monitor = policy::request(
        db,
        root,
        &json!({"kind":"monitor","reason":"核对减少记录","rev":1,"value":{"details":false,"record_checks":false}}),
        "human",
    )?;
    let evaluation = policy::request(
        db,
        root,
        &json!({"kind":"evaluation","reason":"核对删除用例","rev":1,"value":{"cases":["normal"],"repetitions":1}}),
        "human",
    )?;
    let kernel = policy::kernel(
        db,
        &json!({"build":"candidate"}),
        "内核候选差异",
        "co-1",
        "更新内核",
    )?;
    Ok(vec![grant(db, root)?, config, monitor, evaluation, kernel])
}

#[test]
fn signed_changes_check_scope_digest_nonce_and_current_revision() -> Result<()> {
    let (_dir, s) = lab()?;
    let key = SigningKey::random(&mut OsRng);
    let other = SigningKey::random(&mut OsRng);
    let rows = s.write(|db| pending(db, &s.root))?;
    let unchanged = |db: &Connection| -> Result<()> {
        assert_eq!(control::grants(db, "")?["network"], false);
        assert_eq!(body(db, "monitor")?["details"], true);
        assert_eq!(
            body(db, "evaluation")?["cases"].as_array().unwrap().len(),
            3
        );
        assert!(!field(&ensemble::read_config(db, &s.root, "")?, "text").contains("按证据交接"));
        assert!(
            check_release(db, &json!({"build":build()}), &json!({"build":"candidate"})).is_err()
        );
        Ok(())
    };
    s.write(|db| {
        unchanged(db)?;
        assert_eq!(summary(db)?["pending"].as_array().unwrap().len(), 5);
        for row in &rows {
            let detail = detail(db, field(row, "id"))?;
            assert!(approve(db, &s.root, &sign(&key, &detail)).is_err());
        }
        // 挂起时普通消息仍正常收件。人类本机编辑通道不依赖签名。
        crate::ingress::send(db, &json!({"text":"还有一个问题"}))?;
        let path = s.root.join("groups/core/members/co-1/AGENT.md");
        let raw = fs::read_to_string(&path)?;
        fs::write(&path, format!("{raw}\n保留本机编辑通道。"))?;
        assert!(
            field(&ensemble::read_config(db, &s.root, "co-1")?, "text")
                .contains("保留本机编辑通道")
        );
        change_key(db, "enroll", &key, &key, "")?;
        unchanged(db)
    })?;
    for row in rows {
        let id = field(&row, "id");
        let original = s.read(|db| detail(db, id))?;
        let signed = sign(&key, &original);
        assert!(
            s.write(|db| approve(db, &s.root, &sign(&other, &original)))
                .is_err()
        );
        let mut swapped = signed.clone();
        swapped["change"] = json!({"after":null});
        assert!(s.write(|db| approve(db, &s.root, &swapped)).is_err());
        assert!(
            s.write(|db| {
                db.execute("UPDATE proposals SET change='{}' WHERE id=?", [id])?;
                approve(db, &s.root, &signed)
            })
            .is_err()
        );
        assert!(
            s.write(|db| {
                db.execute(
                    "UPDATE proposals SET nonce=? WHERE id=?",
                    params![random(), id],
                )?;
                approve(db, &s.root, &signed)
            })
            .is_err()
        );
        assert_eq!(
            s.write(|db| approve(db, &s.root, &signed))?["applied"],
            true
        );
        assert!(s.write(|db| approve(db, &s.root, &signed)).is_err());
    }
    s.write(|db|{
        assert_eq!(control::grants(db,"")?["network"],true);
        assert!(field(&ensemble::read_config(db,&s.root,"")?,"text").contains("按证据交接"));
        assert_eq!(body(db,"monitor")?["details"],false);
        assert_eq!(body(db,"evaluation")?["cases"],json!(["normal"]));
        check_release(db,&json!({"build":build()}),&json!({"build":"candidate"}))?;
        assert!(check_release(db,&json!({"build":build()}),&json!({"build":"changed"})).is_err());
        let grant=control::apply(db,&s.root,&json!({"id":"","action":"grant","rev":2,"grant":{"network":false,"roots":[]}}))?;
        assert_eq!(grant["rev"],3);
        let monitor=policy::request(db,&s.root,&json!({"kind":"monitor","reason":"加回监控","rev":2,"value":{"details":true,"record_checks":true}}),"human")?;
        assert_eq!(monitor["applied"],true);
        let test=policy::request(db,&s.root,&json!({"kind":"evaluation","reason":"增加用例","rev":2,"value":{"cases":["normal","history","rust"],"repetitions":2}}),"human")?;
        assert_eq!(test["applied"],true);
        let weak=policy::request(db,&s.root,&json!({"kind":"evaluation","reason":"减少复跑","rev":3,"value":{"cases":["normal","history","rust"],"repetitions":1}}),"human")?;
        assert_eq!(weak["pending"],true);
        assert!(!widens(&json!({"roots":["/a"]}),&json!({"roots":["/a/b"]})));
        assert!(widens(&json!({"roots":["/a"]}),&json!({"roots":["/ab"]})));
        Ok(())
    })
}

fn absent(dir: &Path, codes: &[&str]) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            absent(&entry.path(), codes)?;
        }
        if entry.file_type()?.is_file() {
            let data = fs::read(entry.path())?;
            for code in codes {
                ensure!(
                    !data.windows(code.len()).any(|v| v == code.as_bytes()),
                    "有文件包含恢复码"
                );
            }
        }
    }
    Ok(())
}
#[test]
fn recovery_replaces_code_invalidates_all_pending_and_records_failures() -> Result<()> {
    let (_dir, s) = lab()?;
    let old = SigningKey::random(&mut OsRng);
    let new = SigningKey::random(&mut OsRng);
    let next = SigningKey::random(&mut OsRng);
    let enroll = s.write(|db| change_key(db, "enroll", &old, &old, ""))?;
    let code = required(&enroll, "recovery_code")?;
    assert_eq!(code.len(), 53);
    assert!(
        s.write(|db| change_key(db, "enroll", &new, &new, ""))
            .is_err()
    );
    let pending = s.write(|db| pending(db, &s.root))?;
    let (idea, question) = s.write(|db| {
        let incoming = crate::ingress::send(db, &json!({"text":"保留独立提问"}))?;
        let task = required(&incoming, "task_id")?;
        let idea = control::propose(
            db,
            task,
            "co-1",
            json!({"kind":"proposal","title":"监看","text":"是否跟进","watch":{"title":"跟进"}}),
        )?;
        let question = control::propose(
            db,
            task,
            "co-1",
            json!({"kind":"question","title":"样本","text":"使用哪份样本"}),
        )?;
        Ok((idea, question))
    })?;
    let signed = s.read(|db| Ok(sign(&old, &detail(db, field(&pending[0], "id"))?)))?;
    for _ in 0..3 {
        let denied = s.write(|db| change_key(db, "recover", &new, &new, "输错的恢复凭据"))?;
        assert_eq!(denied["rejected"], true);
    }
    let limited = s.write(|db| change_key(db, "recover", &new, &new, code))?;
    assert_eq!(limited["limited"], true);
    s.write(|db| {
        assert_eq!(
            one(
                db,
                "SELECT count(*) n FROM events WHERE kind='approval.recovery_failed'",
                []
            )?["n"],
            4
        );
        assert_eq!(keys::current(db)?["public_key"], public(&old));
        assert_eq!(summary(db)?["pending"].as_array().unwrap().len(), 5);
        let stored = one(db, "SELECT recovery_hash FROM approval_key", [])?;
        assert!(field(&stored, "recovery_hash").starts_with("$argon2id$"));
        db.execute("UPDATE approval_key SET retry_at=0", [])?;
        Ok(())
    })?;
    let recovery = s.write(|db| change_key(db, "recover", &new, &new, code))?;
    let replacement = required(&recovery, "recovery_code")?;
    assert!(code != replacement);
    assert!(s.write(|db| approve(db, &s.root, &signed)).is_err());
    s.read(|db| {
        assert_eq!(
            one(
                db,
                "SELECT count(*) n FROM proposals WHERE state='invalidated'",
                []
            )?["n"],
            5
        );
        assert_eq!(
            one(db, "SELECT state FROM decisions WHERE id=?", [&idea])?["state"],
            "invalidated"
        );
        assert_eq!(
            one(db, "SELECT state FROM decisions WHERE id=?", [&question])?["state"],
            "pending"
        );
        let status = summary(db)?;
        assert_eq!(status["key"]["public_key"], public(&new));
        assert_eq!(status["pending"], json!([]));
        assert!(!status.to_string().contains("recovery"));
        Ok(())
    })?;
    let old_code = s.write(|db| change_key(db, "recover", &next, &next, code))?;
    assert_eq!(old_code["rejected"], true);
    let fresh = s.write(|db| grant(db, &s.root))?;
    let proposal = s.read(|db| detail(db, field(&fresh, "id")))?;
    assert!(
        s.write(|db| approve(db, &s.root, &sign(&old, &proposal)))
            .is_err()
    );
    assert!(
        s.write(|db| change_key(db, "rotate", &next, &old, ""))
            .is_err()
    );
    let rotated = s.write(|db| change_key(db, "rotate", &next, &new, ""))?;
    assert!(rotated.get("recovery_code").is_none());
    assert!(
        s.write(|db| approve(db, &s.root, &sign(&new, &proposal)))
            .is_err()
    );
    let current = s.read(|db| detail(db, field(&fresh, "id")))?;
    assert_ne!(current["nonce"], proposal["nonce"]);
    s.write(|db| approve(db, &s.root, &sign(&next, &current)))?;
    let extra = SigningKey::random(&mut OsRng);
    let restored = s.write(|db| change_key(db, "recover", &extra, &extra, replacement))?;
    assert_eq!(restored["generation"], 4);
    let ui = s.read(|db| crate::view::read(db, &json!({"goal_id":""})))?;
    let export = crate::observer::query(&s, &json!({"kind":"events"}))?;
    let dump = json!([ui, export, s.read(summary)?]).to_string();
    let codes = [
        code,
        replacement,
        required(&restored, "recovery_code")?,
        "输错的恢复凭据",
    ];
    for input in codes {
        assert!(!dump.contains(input));
    }
    absent(&s.root, &codes)
}

pub(crate) fn sign_for_test(db: &Connection, root: &Path, p: &Value) -> Result<Value> {
    if p["pending"] != true {
        return Ok(p.clone());
    }
    let key = SigningKey::random(&mut OsRng);
    change_key(db, "enroll", &key, &key, "")?;
    approve(db, root, &sign(&key, &detail(db, field(p, "id"))?))
}
