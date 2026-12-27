use anyhow::Result;
use e0d::{
    db::{Store, event, now},
    ensemble, observer,
};
use rusqlite::params;
use serde_json::json;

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
                VALUES(?1,'j','t','co-1',1,?2,'done',?3,'fixture','low','test',?4)",params![id,now(),provider,identity])?;
            let limits=if provider=="codex" {
                json!({"primary":{"usedPercent":pct,"windowDurationMins":10080,"resetsAt":reset}})
            }else{json!({"primary":{"rateLimitType":"seven_day","usedPercent":0.5,"resetsAt":reset}})};
            event(db,"identity","t","co-1",json!({"attempt_id":id,"identity":identity,"limits":limits}))?;
            event(db,"usage","t","co-1",json!({"attempt_id":id,"usage":{"total":{"totalTokens":90000},"delta":{"totalTokens":n,"cachedInputTokens":4}}}))?;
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
