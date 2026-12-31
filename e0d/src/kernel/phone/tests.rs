use super::*;
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD as B64},
};
use p256::ecdsa::SigningKey;
use rand_core::OsRng;
use std::{fs, os::unix::fs::PermissionsExt};

fn fixture() -> Result<(tempfile::TempDir, Arc<Runtime>, SigningKey)> {
    let dir = tempfile::tempdir()?;
    let store = Store::create(&dir.path().join("data"))?;
    let key = SigningKey::random(&mut OsRng);
    store.write(|db| {
        db.execute(
            "UPDATE approval_key SET public_key=?,generation=1",
            [STANDARD.encode(key.verifying_key().to_encoded_point(false).as_bytes())],
        )?;
        Ok(())
    })?;
    // 不启动调度、账户探测、用量索引或真实模型。守护线程只接触临时目录的同包组件替身。
    let rt = Runtime::new(store, Default::default())?;
    let helper = dir.path().join("e0-relay");
    fs::write(
        &helper,
        include_str!("../../../tests/fixtures/phone-relay.sh"),
    )?;
    fs::set_permissions(&helper, fs::Permissions::from_mode(0o700))?;
    *rt.phone.helper.lock().unwrap() = Some(helper);
    Ok((dir, rt, key))
}

fn await_status(rt: &Arc<Runtime>, check: impl Fn(&Value) -> bool) -> Result<Value> {
    for _ in 0..150 {
        let s = Phone::desktop(rt, "phone.status", &Value::Null)?;
        if check(&s) {
            return Ok(s);
        }
        ensure!(s["error"] == "", "{}", s["error"]);
        thread::sleep(Duration::from_millis(20));
    }
    bail!("等待手机入口超时")
}

fn begin(rt: &Arc<Runtime>) -> Result<Value> {
    Phone::desktop(
        rt,
        "phone.setup",
        &json!({"host":"phone.example.test","login":"test-server"}),
    )?;
    await_status(rt, |s| s["listening"] == true)
}

fn stopped(dir: &Path) -> Result<()> {
    assert_eq!(
        fs::read_to_string(dir.join("started"))?,
        fs::read_to_string(dir.join("stopped"))?
    );
    let proxy = fs::read_to_string(dir.join("proxy"))?;
    assert!(!Path::new(&proxy).exists());
    Ok(())
}

#[test]
fn only_one_signed_pair_is_visible_and_expires() -> Result<()> {
    use p256::ecdsa::{Signature, signature::Signer};
    let (dir, rt, key) = fixture()?;
    let status = begin(&rt)?;
    assert_eq!(status["enabled"], false);
    assert!(status["pending"].is_null());
    let start = now();
    let challenge = Phone::desktop(&rt, "phone.challenge", &json!({}))?;
    assert!(Phone::desktop(&rt, "phone.status", &Value::Null)?["pending"].is_null());
    let confirm = |c: &Value| -> Result<Value> {
        let sig: Signature = key.sign(&STANDARD.decode(required(c, "payload")?)?);
        Phone::desktop(
            &rt,
            "phone.confirm",
            &json!({"id":c["id"],"signature":STANDARD.encode(sig.to_bytes())}),
        )
    };
    Phone::desktop(&rt, "phone.cancel", &Value::Null)?;
    assert!(confirm(&challenge).is_err());
    let next = Phone::desktop(&rt, "phone.challenge", &json!({}))?;
    assert!(confirm(&challenge).is_err());
    confirm(&next)?;
    assert!(confirm(&next).is_err());
    let status = Phone::desktop(&rt, "phone.status", &Value::Null)?;
    assert!(field(&status["pending"], "qr").starts_with("data:image/svg+xml"));
    assert!(status["pending"]["expires"].as_i64().unwrap() >= start + 300_000);
    let app = rt
        .phone
        .state
        .lock()
        .unwrap()
        .server
        .as_ref()
        .unwrap()
        .app
        .clone();
    app.auth.pair.lock().unwrap().as_mut().unwrap().expires = now() - 1;
    assert!(Phone::desktop(&rt, "phone.status", &Value::Null)?["pending"].is_null());
    Phone::desktop(&rt, "phone.disable", &Value::Null)?;
    stopped(dir.path())
}

#[test]
fn same_preview_must_be_approved_before_dns_and_certificate() -> Result<()> {
    let (dir, rt, _) = fixture()?;
    fs::write(dir.path().join("conflict"), "")?;
    fs::write(dir.path().join("dns"), "")?;
    Phone::desktop(
        &rt,
        "phone.setup",
        &json!({"host":"phone.example.test","login":"test-server"}),
    )?;
    let status = await_status(&rt, |s| s["setup"]["state"] == "conflict")?;
    assert!(field(&status["setup"], "preview").contains("443"));
    assert!(Phone::desktop(&rt, "phone.approve", &json!({"digest":"other"})).is_err());
    assert!(Phone::desktop(&rt, "phone.challenge", &json!({})).is_err());
    Phone::desktop(&rt, "phone.approve", &json!({"digest":"test"}))?;
    let step = await_status(&rt, |s| s["setup"]["state"] == "dns")?;
    assert_eq!(step["setup"]["records"].as_array().unwrap().len(), 2);
    assert!(step["pending"].is_null() && !step.to_string().contains("test-server"));
    fs::write(dir.path().join("confirmed"), "")?;
    let status = await_status(&rt, |s| s["listening"] == true)?;
    assert_eq!(status["origin"], "https://phone.example.test");
    let path = fs::read_to_string(dir.path().join("proxy"))?;
    assert_eq!(
        fs::metadata(Path::new(&path).parent().unwrap())?
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
    assert_eq!(
        fs::metadata(rt.store.root.join("phone"))?
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
    Phone::desktop(&rt, "phone.disable", &Value::Null)?;
    stopped(dir.path())
}

#[test]
fn upgrade_invalidates_the_previous_origin_only_once() -> Result<()> {
    let (dir, rt, _) = fixture()?;
    rt.store.write(|db|{
        db.execute_batch(include_str!("../../../tests/fixtures/repairs-schema.sql"))?;
        db.execute_batch("PRAGMA user_version=7;
            UPDATE phone_access SET enabled=1,host='old.example.test',vapid='old';
            INSERT INTO phone_devices VALUES('a','一','old.example.test','c1','{}',1),('b','二','old.example.test','c2','{}',1);
            INSERT INTO phone_push VALUES('endpoint','a','','',1);
            INSERT INTO phone_sessions VALUES('token','b',1);
            INSERT INTO phone_approvals VALUES('p','一');")?;
        crate::record::migrate(db)?;
        assert_eq!(one(db,"SELECT user_version FROM pragma_user_version",[])?["user_version"],9);
        assert_eq!(one(db,"SELECT enabled,host,vapid FROM phone_access",[])?,json!({"enabled":0,"host":"","vapid":""}));
        for table in ["phone_devices","phone_sessions","phone_push"]{
            assert_eq!(one(db,&format!("SELECT count(*) n FROM {table}"),[])?["n"],0);
        }
        assert_eq!(one(db,"SELECT device_name FROM phone_approvals",[])?["device_name"],"一");
        db.execute("UPDATE phone_access SET enabled=1,host='phone.example.test'",[])?;
        crate::record::migrate(db)?;
        assert_eq!(config(db)?["enabled"],1);
        Ok(())
    })?;
    Phone::resume(&rt)?;
    let s = await_status(&rt, |s| s["listening"] == true)?;
    assert_eq!(s["origin"], "https://phone.example.test");
    Phone::desktop(&rt, "phone.disable", &Value::Null)?;
    stopped(dir.path())
}

#[test]
fn reenable_requires_current_mac_signature_and_preserves_only_registration() -> Result<()> {
    use p256::ecdsa::{Signature, signature::Signer};
    let (dir, rt, key) = fixture()?;
    rt.store.write(|db| {
        db.execute(
            "INSERT INTO phone_devices VALUES('d','测试机','phone.example.test','c','{}',1)",
            [],
        )?;
        Ok(())
    })?;
    let status = begin(&rt)?;
    assert_eq!(status["origin"], "https://phone.example.test");
    let challenge = Phone::desktop(&rt, "phone.challenge", &json!({"enable_only":true}))?;
    let mut pair = json!({"id":challenge["id"]});
    assert!(Phone::desktop(&rt, "phone.confirm", &pair).is_err());
    let sig: Signature = key.sign(b"other");
    pair["signature"] = json!(STANDARD.encode(sig.to_bytes()));
    assert!(Phone::desktop(&rt, "phone.confirm", &pair).is_err());
    assert_eq!(
        Phone::desktop(&rt, "phone.status", &Value::Null)?["enabled"],
        false
    );
    let sig: Signature = key.sign(&STANDARD.decode(required(&challenge, "payload")?)?);
    pair["signature"] = json!(STANDARD.encode(sig.to_bytes()));
    Phone::desktop(&rt, "phone.confirm", &pair)?;
    assert!(Phone::desktop(&rt, "phone.confirm", &pair).is_err());
    let local = rt.store.write(|db| {
        db.execute(
            "INSERT INTO phone_sessions VALUES(?,'d',?)",
            params![sha("phone"), now() + 10000],
        )?;
        let row = config(db)?;
        Ok(Site {
            host: field(&row, "host").into(),
        })
    })?;
    let session = || rt.store.read(|db| auth::session(db, &local, "phone"));
    assert!(session().is_ok());
    let off = Phone::desktop(&rt, "phone.disable", &Value::Null)?;
    assert_eq!(off["enabled"], false);
    assert_eq!(off["awake"], false);
    assert_eq!(off["listening"], false);
    assert_eq!(off["devices"][0]["name"], "测试机");
    assert!(session().is_err());
    stopped(dir.path())
}

#[test]
fn failures_are_throttled_and_revocation_cascades() -> Result<()> {
    let (_dir, rt, _) = fixture()?;
    rt.store.write(|db|{
        let first=auth::attempt::<()>(db,"login",||bail!("无效"))?.unwrap_err();
        let limited=auth::attempt::<()>(db,"login",||Ok(()))?.unwrap_err();
        assert_eq!(first,limited);
        db.execute("UPDATE phone_limits SET retry_at=0",[])?;
        let next=auth::attempt::<()>(db,"login",||bail!("无效"))?.unwrap_err();
        assert!(next>=first+1000);
        assert_eq!(one(db,"SELECT count(*) n FROM events WHERE kind='phone.auth_failed'",[])?["n"],3);
        db.execute_batch("INSERT INTO phone_devices VALUES('d','手机','phone.example.test','c','{}',1);
            INSERT INTO phone_sessions VALUES('token','d',1);INSERT INTO phone_push VALUES('endpoint','d','','',1);")?;
        auth::revoke(db,"d")?;
        assert_eq!(one(db,"SELECT (SELECT count(*) FROM phone_sessions)+(SELECT count(*) FROM phone_push) n",[])?["n"],0);
        Ok(())
    })
}

#[test]
fn encrypted_reply_has_one_destination_and_no_progress_notification() -> Result<()> {
    let (_dir, rt, key) = fixture()?;
    let store = &rt.store;
    let site = Site {
        host: "phone.example.test".into(),
    };
    let secret = web_push_native::p256::SecretKey::from_slice(&key.to_bytes()).unwrap();
    let auth = [11u8; 16];
    store.write(|db|{
        push::init(db)?;
        db.execute_batch("UPDATE phone_access SET enabled=1,host='phone.example.test';
            INSERT INTO phone_devices VALUES('d','手机','phone.example.test','c','{}',1)")?;
        let device=json!({"id":"d"});
        let mut sub=json!({"endpoint":"https://127.0.0.1/","keys":{"p256dh":B64.encode(key.verifying_key().to_encoded_point(false).as_bytes()),"auth":B64.encode(auth)}});
        assert!(push::subscribe(db,&device,&sub).is_err());
        sub["endpoint"]=json!("https://web.push.apple.com/unit");
        push::subscribe(db,&device,&sub)?;
        assert_eq!(push::settings(db,&device)?["subscribed"],true);
        let m=ingress::send(db,&json!({"text":"看看进度"}))?;
        let task=field(&m,"task_id");
        message(db,task,"co-1","progress","继续处理",json!({}))?;
        message(db,task,"co-1","answer","已完成。后面这句不推送。",json!({}))?;
        Ok(())
    })?;
    assert_eq!(
        push::desktop(&rt, &json!({"away":false}))?
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(push::desktop(&rt, &json!({"away":true}))?, json!([]));
    let mut calls = 0;
    for _ in 0..2 {
        push::send_with(store, &site, true, |req| {
            calls += 1;
            assert_eq!(req.headers()["content-encoding"], "aes128gcm");
            let jwt = req.headers()["authorization"]
                .to_str()?
                .split('.')
                .nth(1)
                .unwrap();
            let claims: Value = serde_json::from_slice(&B64.decode(jwt)?)?;
            assert_eq!(claims["sub"], site.origin());
            let clear = web_push_native::decrypt(req.into_body(), &secret, &auth).unwrap();
            let data: Value = serde_json::from_slice(&clear)?;
            assert_eq!(data["body"], "已完成。");
            assert_eq!(data["title"], "co-1");
            assert!(data["message_id"].is_string());
            Ok(201)
        })?;
    }
    assert_eq!(calls, 1);
    assert_eq!(push::desktop(&rt, &json!({"away":false}))?, json!([]));
    for _ in 0..2 {
        crate::kernel::egress::publish(&rt, "出口暂时不可用")?;
        push::send_with(store, &site, false, |req| {
            calls += 1;
            let clear = web_push_native::decrypt(req.into_body(), &secret, &auth).unwrap();
            let data: Value = serde_json::from_slice(&clear)?;
            assert_eq!(data["body"], "出口暂时不可用");
            Ok(201)
        })?;
    }
    assert_eq!(calls, 2);
    let pending = push::desktop(&rt, &json!({"away":true}))?;
    assert_eq!(pending[0]["kind"], "egress");
    crate::kernel::egress::publish(&rt, "")?;
    assert_eq!(push::desktop(&rt, &json!({"away":true}))?, json!([]));
    Ok(())
}

#[cfg(target_os = "macos")]
#[test]
fn idle_power_assertion_is_released() -> Result<()> {
    let mut p = power::Power::default();
    p.set(false, true)?;
    assert!(!p.held());
    p.set(true, false)?;
    assert!(!p.held());
    p.set(true, true)?;
    assert!(p.held());
    let visible = || -> Result<bool> {
        let result = std::process::Command::new("/usr/bin/pmset")
            .args(["-g", "assertions"])
            .output()?;
        let pid = format!("pid {}(", std::process::id());
        Ok(String::from_utf8(result.stdout)?.lines().any(|s| {
            s.contains(&pid)
                && s.contains("e0 Phone Access")
                && s.contains("PreventUserIdleSystemSleep")
        }))
    };
    assert!(visible()?);
    p.set(true, false)?;
    assert!(!p.held());
    assert!(!visible()?);
    p.set(true, true)?;
    assert!(p.held());
    p.sync(false)?;
    assert!(!p.held());
    assert!(!visible()?);
    Ok(())
}
