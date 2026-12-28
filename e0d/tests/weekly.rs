use anyhow::Result;
use e0d::{
    db::{Store, event, now},
    ensemble, observer,
};
use rusqlite::params;
use serde_json::{Value, json};

#[test]
fn account_and_provider_isolation_across_attempts_and_index_rebuilds() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let store = Store::create(&dir.path().join("额度隔离"))?;
    store.write(|db| ensemble::init(db, &store.root))?;
    let query = || observer::query(&store, &json!({"kind":"weekly"}));
    assert_eq!(query()?["accounts"], json!([]));
    let reset = now() + 3600000;
    store.write(|db|{
        for (id,provider,identity,n,pct) in [("a","codex","private-one",100,15),("b","codex","private-two",200,45),
          ("c","codex","private-one",30,20),("d","claude","private-one",52,0)] {
            db.execute("INSERT INTO attempts(id,job_id,task_id,member_id,rev,created_at,state,provider,model,effort,build,identity)
                VALUES(?1,'j','t','co-1',1,?2,'done',?3,?5,'low','test',?4)",params![id,now(),provider,identity,
                    if provider=="claude" {"claude-opus-4-6"} else {"gpt-6.3-astra"}])?;
            let limits=if provider=="codex" {
                json!({"primary":{"usedPercent":pct,"windowDurationMins":10080,"resetsAt":reset}})
            }else{json!({"primary":{"rateLimitType":"seven_day","usedPercent":0.5,"resetsAt":reset}})};
            event(db,"identity","t","co-1",json!({"attempt_id":id,"identity":identity,"limits":limits}))?;
            event(db,"usage","t","co-1",json!({"attempt_id":id,"usage":{"estimatedCostUSD":0.23,"total":{"totalTokens":90000},"delta":{"totalTokens":n,"cachedInputTokens":4,"inputTokens":if provider=="claude"{n-9}else{n-5},"outputTokens":5}}}))?;
        }
        Ok(())
    })?;
    let result = query()?;
    assert!(!result.to_string().contains("private-"));
    let rows = result["accounts"].as_array().unwrap();
    assert_eq!(rows.len(), 3);
    for row in rows {
        assert_eq!(row["daily"].as_array().unwrap().len(), 30);
        assert_eq!(row["minutes"].as_array().unwrap().len(), 60);
        for key in ["daily", "minutes"] {
            let total: u64 = row[key]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|v| v.as_u64())
                .sum();
            assert_eq!(total, row["current"]["tokens"]);
        }
    }
    let find = |n| &rows.iter().find(|a| a["current"]["tokens"] == n).unwrap()["current"];
    assert_eq!(find(52)["used"], 0.5);
    assert_eq!(
        find(52)["usd"],
        (43. * 5. + 4. * 0.5 + 5. * 25.) / 1_000_000.
    );
    assert_eq!(find(52)["unassigned_usd"], find(52)["usd"]);
    let cost = (112. * 8. + 8. * 0.4 + 10. * 40.) / 1_000_000.;
    assert!((find(130)["usd"].as_f64().unwrap() - cost).abs() < 1e-12);
    for row in rows {
        assert_eq!(row["daily_usd"][29], row["current"]["usd"]);
        assert_eq!(
            row["minutes_usd"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(Value::as_f64)
                .sum::<f64>(),
            row["current"]["usd"].as_f64().unwrap()
        );
    }
    assert_eq!(find(130)["cached"], 8);
    assert_eq!(find(130)["per_point"], 20.0);
    assert_eq!(find(200)["used"], 45.0);
    assert!(find(200)["capacity"].is_null());
    std::fs::remove_file(store.root.join("observer/index.sqlite"))?;
    let again = query()?;
    assert_eq!(again["cursor"], result["cursor"]);
    assert_eq!(again["accounts"], result["accounts"]);
    Ok(())
}

#[test]
fn subscription_and_paid_usage_share_one_price_basis_across_views() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let store = Store::create(&dir.path().join("折算核对"))?;
    store.write(|db| {
        ensemble::init(db, &store.root)?;
        for (id,provider,model,billing,delta) in [
            ("sub","codex","gpt-6.3-astra","subscription",json!({"totalTokens":101218000,"inputTokens":101000000,"cachedInputTokens":98800000,"outputTokens":218000})),
            ("extra","claude","default","extra",json!({"totalTokens":4000000,"inputTokens":1000000,"cachedInputTokens":1000000,"cacheWriteInputTokens":1000000,"outputTokens":1000000})),
            ("unknown","codex","gpt-6.3-astra","",json!({"totalTokens":1000000,"inputTokens":1000000,"cachedInputTokens":0,"outputTokens":0}))
        ] {
            db.execute("INSERT INTO attempts(id,job_id,task_id,member_id,rev,created_at,state,provider,model,effort,build,identity)
                VALUES(?1,'j','t','co-1',1,?2,'done',?3,?4,'low','test','fixture')",params![id,now(),provider,model])?;
            let mut usage=json!({"delta":delta,"estimatedCostUSD":900});
            if !billing.is_empty() { usage["billing"]=json!(billing); }
            if provider=="claude" { usage["model"]=json!("default"); usage["modelUsage"]=json!({"claude-sonnet-4-6":{}}); }
            event(db,"usage","t","co-1",json!({"attempt_id":id,"usage":usage}))?;
        }
        Ok(())
    })?;
    let meter = observer::query(&store, &json!({"kind":"meter"}))?;
    let rows = meter["hours"].as_array().unwrap();
    let sub = rows.iter().find(|row| row["subscription"] == true).unwrap();
    assert_eq!(sub["usd"], 65.84);
    assert_eq!(sub["rates"], json!([8., 0.4, 40.]));
    assert_eq!(sub["subscription_usd"], 65.84);
    assert_eq!(sub["extra_usd"], 0.);
    let claude = rows.iter().find(|row| row["provider"] == "claude").unwrap();
    assert_eq!(claude["model"], "claude-sonnet-4-6");
    assert_eq!(claude["selected_model"], "default");
    assert_eq!(claude["rates"], json!([3., 0.3, 15.]));
    assert_eq!(claude["input"], 3_000_000);
    assert_eq!(claude["usd"], 21.3);
    assert!((meter["lifetime"].as_f64().unwrap() - 95.14).abs() < 1e-10);
    assert_eq!(meter["lifetime_spend"]["subscription_usd"], 65.84);
    assert_eq!(meter["lifetime_spend"]["extra_usd"], 21.3);
    assert_eq!(meter["lifetime_spend"]["unassigned_usd"], 8.);
    let weekly = observer::query(&store, &json!({"kind":"weekly"}))?;
    for a in weekly["accounts"].as_array().unwrap() {
        assert_eq!(a["daily_usd"][29], a["current"]["usd"]);
        assert_eq!(a["daily_spend"][29]["extra_usd"], a["current"]["extra_usd"]);
        if a["provider"] == "codex" {
            assert_eq!(a["current"]["subscription_usd"], 65.84);
            assert_eq!(a["current"]["unassigned_usd"], 8.);
        } else {
            assert_eq!(a["current"]["extra_usd"], 21.3);
        }
    }
    // 只有累计值、没有本次增量的回执不能把一笔完整金额伪装成整个周期的合计。
    store.write(|db| {
        event(
            db,
            "usage",
            "t",
            "co-1",
            json!({"attempt_id":"sub","usage":{
            "billing":"subscription","total":{"totalTokens":101218000},"delta":{}}}),
        )?;
        Ok(())
    })?;
    let weekly = observer::query(&store, &json!({"kind":"weekly"}))?;
    let codex = weekly["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["provider"] == "codex")
        .unwrap();
    assert!(codex["current"]["usd"].is_null());
    assert!(codex["daily_usd"][29].is_null());
    assert_eq!(codex["current"]["unassigned_usd"], 8.);
    assert_eq!(codex["current"]["missing_models"], json!([]));
    Ok(())
}
