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
    // 不启动调度、账户探测、用量索引或真实模型。守护线程只接触临时目录的命令替身。
    let rt = Runtime::new(store, Default::default())?;
    let cli = dir.path().join("tailscale");
    fs::write(
        &cli,
        include_str!("../../../tests/fixtures/phone-tailscale.sh"),
    )?;
    fs::set_permissions(&cli, fs::Permissions::from_mode(0o700))?;
    *rt.phone.cli.lock().unwrap() = Some(cli);
    Ok((dir, rt, key))
}

#[test]
fn staged_funnel_expires_preserves_other_services_and_denies_unsigned_changes() -> Result<()> {
    let (dir, rt, _) = fixture()?;
    let status = Phone::desktop(&rt, "phone.begin", &Value::Null)?;
    assert_eq!(status["enabled"], false);
    assert_eq!(status["origin"], "https://mac.example.ts.net");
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
    for _ in 0..60 {
        if !Phone::desktop(&rt, "phone.status", &Value::Null)?["published"]
            .as_bool()
            .unwrap()
        {
            break;
        }
        thread::sleep(Duration::from_millis(50))
    }
    assert_eq!(
        Phone::desktop(&rt, "phone.status", &Value::Null)?["listening"],
        false
    );
    let calls = fs::read_to_string(dir.path().join("calls"))?;
    assert!(calls.contains("funnel --bg --https=443 http://127.0.0.1:"));
    assert!(calls.contains("funnel --https=443 off"));
    assert!(!calls.contains("8443 off") && !calls.contains("reset"));
    Ok(())
}

#[test]
fn restart_reuses_port_and_renamed_host_requires_pairing() -> Result<()> {
    for renamed in [false, true] {
        let (dir, rt, _) = fixture()?;
        let port = TcpListener::bind(("127.0.0.1", 0))?.local_addr()?.port();
        rt.store.write(|db|{
            db.execute("UPDATE phone_access SET enabled=1,host='mac.example.ts.net',local_port=?,port=443,published=1",[port])?;
            db.execute_batch("INSERT INTO phone_devices VALUES('d','测试机','mac.example.ts.net','c','{}',1);
                INSERT INTO phone_sessions VALUES('s','d',9999999999999)")?;
            Ok(())
        })?;
        if renamed {
            fs::write(dir.path().join("node-status"),json!({
                "BackendState":"Running","CertDomains":["new.example.ts.net"],
                "Self":{"DNSName":"new.example.ts.net.","CapMap":{"funnel":[],"https://tailscale.com/cap/funnel-ports?ports=443":[]}}
            }).to_string())?;
        }
        Phone::resume(&rt)?;
        let mut status = Value::Null;
        for _ in 0..60 {
            status = Phone::desktop(&rt, "phone.status", &Value::Null)?;
            if status["listening"] == true || status["enabled"] == false {
                break;
            }
            thread::sleep(Duration::from_millis(50))
        }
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
            Phone::desktop(&rt, "phone.disable", &Value::Null)?;
        }
    }
    Ok(())
}

#[test]
fn replaced_forward_is_not_removed_and_legacy_commands_are_scoped() -> Result<()> {
    let (dir, rt, _) = fixture()?;
    fs::write(dir.path().join("version"), "1.48.1")?;
    let cli = rt.phone.inspect()?;
    let site = cli.choose(4444)?;
    cli.publish(&site, false)?;
    fs::write(dir.path().join("proxy"), "http://127.0.0.1:5555")?;
    cli.remove(&site)?;
    assert!(!fs::read_to_string(dir.path().join("calls"))?.contains("off"));
    fs::write(dir.path().join("proxy"), "http://127.0.0.1:4444")?;
    cli.remove(&site)?;
    let calls = fs::read_to_string(dir.path().join("calls"))?;
    assert!(calls.contains("funnel 443 off") && calls.contains("serve https:443 / off"));
    Ok(())
}

#[test]
fn prerequisites_and_public_ports_follow_the_local_cli() -> Result<()> {
    let (dir, rt, _) = fixture()?;
    fs::write(dir.path().join("version"), "1.38.2")?;
    assert!(
        rt.phone
            .inspect()
            .err()
            .unwrap()
            .to_string()
            .contains("1.38.3")
    );
    fs::write(dir.path().join("version"), "1.38.3")?;
    let mut node = json!({"BackendState":"NeedsLogin"});
    let check = |node: &Value, expected: &str| -> Result<()> {
        fs::write(dir.path().join("node-status"), node.to_string())?;
        assert!(
            rt.phone
                .inspect()
                .err()
                .unwrap()
                .to_string()
                .contains(expected)
        );
        Ok(())
    };
    check(&node, "登录")?;
    node["BackendState"] = json!("Running");
    check(&node, "MagicDNS")?;
    node["Self"] = json!({"DNSName":"mac.example.ts.net."});
    check(&node, "HTTPS")?;
    node["CertDomains"] = json!(["mac.example.ts.net"]);
    check(&node, "Funnel")?;
    node["Self"]["Capabilities"] = json!([
        "funnel",
        "https://tailscale.com/cap/funnel-ports?ports=443%2C8443%2C10000"
    ]);
    fs::write(dir.path().join("node-status"), node.to_string())?;
    let cli = rt.phone.inspect()?;
    let existing = dir.path().join("existing");
    fs::write(&existing, "null")?;
    let site = cli.choose(4101)?;
    assert_eq!(site.origin(), "https://mac.example.ts.net:8443");
    fs::write(
        &existing,
        r#"{"Web":{"mac.example.ts.net:8443":{}},"Foreground":{"service":{"TCP":{"443":{}}}}}"#,
    )?;
    assert_eq!(cli.choose(4101)?.port, 10000);
    fs::write(&existing, r#"{"TCP":{"443":{},"8443":{},"10000":{}}}"#)?;
    assert!(cli.choose(4101).is_err());
    assert!(!fs::read_to_string(dir.path().join("calls"))?.contains("funnel --"));
    Ok(())
}

#[test]
fn reenable_requires_current_mac_signature_and_preserves_only_registration() -> Result<()> {
    use p256::ecdsa::{Signature, signature::Signer};
    let (dir, rt, key) = fixture()?;
    fs::write(dir.path().join("existing"), "{}")?;
    rt.store.write(|db| {
        db.execute(
            "INSERT INTO phone_devices VALUES('d','测试机','mac.example.ts.net','c','{}',1)",
            [],
        )?;
        Ok(())
    })?;
    let status = Phone::desktop(&rt, "phone.begin", &Value::Null)?;
    assert_eq!(status["origin"], "https://mac.example.ts.net:8443");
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
        Ok(Site::from_row(&config(db)?))
    })?;
    let session = || rt.store.read(|db| auth::session(db, &local, "phone"));
    assert!(session().is_ok());
    let off = Phone::desktop(&rt, "phone.disable", &Value::Null)?;
    assert_eq!(off["enabled"], false);
    assert_eq!(off["awake"], false);
    assert_eq!(off["published"], false);
    assert_eq!(off["devices"][0]["name"], "测试机");
    assert!(session().is_err());
    assert!(fs::read_to_string(dir.path().join("calls"))?.contains("funnel --https=8443 off"));
    Ok(())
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
        db.execute_batch("INSERT INTO phone_devices VALUES('d','手机','mac.example.ts.net','c','{}',1);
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
        host: "mac.example.ts.net".into(),
        port: 8443,
        local: 9999,
    };
    let secret = web_push_native::p256::SecretKey::from_slice(&key.to_bytes()).unwrap();
    let auth = [11u8; 16];
    store.write(|db|{
        push::init(db)?;
        db.execute_batch("UPDATE phone_access SET enabled=1,host='mac.example.ts.net',port=8443;
            INSERT INTO phone_devices VALUES('d','手机','mac.example.ts.net','c','{}',1)")?;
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
