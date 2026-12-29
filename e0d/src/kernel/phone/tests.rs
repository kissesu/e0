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
    let helper = dir.path().join("e0-funnel");
    fs::write(
        &helper,
        include_str!("../../../tests/fixtures/phone-funnel.sh"),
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
    Phone::desktop(rt, "phone.begin", &Value::Null)?;
    await_status(rt, |s| s["listening"] == true)
}

fn stopped(dir: &Path) -> Result<()> {
    assert_eq!(
        fs::read_to_string(dir.join("started"))?,
        fs::read_to_string(dir.join("stopped"))?
    );
    let proxy = fs::read_to_string(dir.join("proxy"))?;
    assert!(std::net::TcpStream::connect(proxy.strip_prefix("http://").unwrap()).is_err());
    Ok(())
}

#[test]
fn staged_funnel_expires_and_denies_unsigned_changes() -> Result<()> {
    let (dir, rt, _) = fixture()?;
    let status = begin(&rt)?;
    assert_eq!(status["enabled"], false);
    assert_eq!(status["origin"], "https://e0.example.ts.net");
    assert!(field(&status["pending"], "qr").starts_with("data:image/svg+xml"));
    assert!(Phone::desktop(&rt, "phone.confirm", &json!({"code":"000000"})).is_err());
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
    let mut current = app.auth.pair.lock().unwrap();
    let pair = current.as_mut().unwrap();
    pair.expires = now() - 1;
    drop(current);
    assert!(!app.auth.pair_open("/pair/start", ""));
    await_status(&rt, |s| s["listening"] == false)?;
    stopped(dir.path())
}

#[test]
fn login_and_funnel_links_are_only_available_for_the_current_step() -> Result<()> {
    let (dir, rt, _) = fixture()?;
    fs::write(dir.path().join("login"), "")?;
    let status = Phone::desktop(&rt, "phone.status", &Value::Null)?;
    assert!(status["setup"].is_null() && !dir.path().join("started").exists());
    Phone::desktop(&rt, "phone.begin", &Value::Null)?;
    for (name, path, flag) in [
        ("login", "a", "authenticated"),
        ("funnel", "admin", "approved"),
    ] {
        let status = await_status(&rt, |s| s["setup"] == name)?;
        assert!(status["pending"].is_null() && status["listening"] == false);
        assert!(!status.to_string().contains("e0-isolated"));
        let url = Phone::desktop(&rt, "phone.link", &json!({"step":name}))?;
        assert_eq!(
            url["url"],
            format!("https://login.tailscale.com/{path}/e0-isolated")
        );
        assert!(Phone::desktop(&rt, "phone.link", &json!({"step":"other"})).is_err());
        fs::write(dir.path().join(flag), "")?;
    }
    let ready = await_status(&rt, |s| s["listening"] == true)?;
    assert!(ready["pending"]["qr"].is_string() && ready["setup"].is_null());
    assert!(Phone::desktop(&rt, "phone.link", &json!({"step":"login"})).is_err());
    Phone::desktop(&rt, "phone.cancel", &Value::Null)?;
    assert_eq!(
        fs::metadata(rt.store.root.join("tsnet"))?
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
    stopped(dir.path())
}

#[test]
fn restart_reuses_port_and_renamed_host_requires_pairing() -> Result<()> {
    for renamed in [false, true] {
        let (dir, rt, _) = fixture()?;
        let port = TcpListener::bind(("127.0.0.1", 0))?.local_addr()?.port();
        rt.store.write(|db| {
            db.execute(
                "UPDATE phone_access SET enabled=1,host='e0.example.ts.net',local_port=?",
                [port],
            )?;
            db.execute_batch(
                "INSERT INTO phone_devices VALUES('d','测试机','e0.example.ts.net','c','{}',1);
                INSERT INTO phone_sessions VALUES('s','d',9999999999999)",
            )?;
            Ok(())
        })?;
        if renamed {
            fs::write(dir.path().join("host"), "new.example.ts.net")?;
        } else {
            fs::write(dir.path().join("watch"), "")?;
        }
        Phone::resume(&rt)?;
        let status = await_status(&rt, |s| s["listening"] == true || s["enabled"] == false)?;
        assert_eq!(status["devices"].as_array().unwrap().len(), 1);
        assert_eq!(status["listening"], !renamed);
        assert_eq!(status["enabled"], !renamed);
        if renamed {
            assert!(field(&status, "error").contains("重新配对"));
            assert_eq!(
                rt.store
                    .read(|db| one(db, "SELECT count(*) n FROM phone_sessions", []))?["n"],
                0
            );
        } else {
            assert_eq!(
                fs::read_to_string(dir.path().join("proxy"))?,
                format!("http://127.0.0.1:{port}")
            );
            fs::write(dir.path().join("removed"), "")?;
            let status = await_status(&rt, |s| s["setup"] == "login")?;
            assert!(status["enabled"] == false && status["listening"] == false);
            assert_eq!(
                rt.store
                    .read(|db| one(db, "SELECT count(*) n FROM phone_sessions", []))?["n"],
                0
            );
            Phone::desktop(&rt, "phone.disable", &Value::Null)?;
        }
        stopped(dir.path())?;
    }
    Ok(())
}

#[test]
fn invalid_funnel_host_does_not_open_a_pairing_window() -> Result<()> {
    let (dir, rt, _) = fixture()?;
    fs::write(dir.path().join("host"), "outside.example.org")?;
    Phone::desktop(&rt, "phone.begin", &Value::Null)?;
    let s = await_status(&rt, |s| s["error"] != "")?;
    assert!(s["pending"].is_null() && s["listening"] == false);
    stopped(dir.path())
}

#[test]
fn reenable_requires_current_mac_signature_and_preserves_only_registration() -> Result<()> {
    use p256::ecdsa::{Signature, signature::Signer};
    let (dir, rt, key) = fixture()?;
    rt.store.write(|db| {
        db.execute(
            "INSERT INTO phone_devices VALUES('d','测试机','e0.example.ts.net','c','{}',1)",
            [],
        )?;
        Ok(())
    })?;
    let status = begin(&rt)?;
    assert_eq!(status["origin"], "https://e0.example.ts.net");
    let mut pair = status["pending"].clone();
    assert_eq!(pair["enable_only"], true);
    let challenge = Phone::desktop(&rt, "phone.challenge", &pair)?;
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
            local: row["local_port"].as_u64().unwrap() as u16,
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
        db.execute_batch("INSERT INTO phone_devices VALUES('d','手机','e0.example.ts.net','c','{}',1);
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
        host: "e0.example.ts.net".into(),
        local: 9999,
    };
    let secret = web_push_native::p256::SecretKey::from_slice(&key.to_bytes()).unwrap();
    let auth = [11u8; 16];
    store.write(|db|{
        push::init(db)?;
        db.execute_batch("UPDATE phone_access SET enabled=1,host='e0.example.ts.net';
            INSERT INTO phone_devices VALUES('d','手机','e0.example.ts.net','c','{}',1)")?;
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
        push::send_with(store, &site, |req| {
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
