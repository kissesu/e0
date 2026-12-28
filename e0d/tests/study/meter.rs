//! 在空白库按当时的采样时间追加历史回执。原生客户端不参与，不修改已有事件。
#[path = "scratch.rs"]
mod scratch;
use super::*;
use chrono::{Days, Local, TimeZone};

const DAY: i64 = 86_400_000;

fn samples(store: &Store) -> Result<()> {
    let instant = Local::now();
    let end = instant.timestamp_millis();
    store.write(|db| {
        let mut prev: String = db.query_row("SELECT hash FROM events ORDER BY seq DESC LIMIT 1", [],|r| r.get(0))?;
        db.execute("INSERT INTO tasks(id,flow_id,goal_id,group_id,member_id,source,title,state,created_at,updated_at,origin,snapshot,cleaned)
            VALUES('sample','flow','','core','co-1','','核对历史用量','done',?1,?2,'','{}',1)",[end-75*DAY,end])?;
        for day in [75,45].into_iter().chain((0..30).rev()){
            let at=if day==0 {end} else {
                let date=instant.date_naive().checked_sub_days(Days::new(day as u64)).unwrap();
                Local.from_local_datetime(&date.and_hms_opt(12,0,0).unwrap()).single().unwrap().timestamp_millis()
            };
            for (index,(provider,model,member)) in [
                ("claude","claude-opus-4-6","re-1"),
                ("codex","gpt-6.3-astra","co-1"),
                ("codex","gpt-6.2-sol","en-1"),
                ("codex","gpt-6-luna","ve-1"),
                ("codex","gpt-6.1-terra","ch-1")
            ].into_iter().enumerate(){
                if day>30 && index!=0 || day==0 && index==0 {continue}
                let key=format!("sample-{day}-{index}");
                db.execute("INSERT INTO attempts(id,job_id,task_id,member_id,rev,created_at,ended_at,state,provider,model,effort,build,identity)
                    VALUES(?1,?1,'sample',?2,1,?3,?3,'done',?4,?5,'low','test',?4)",
                    params![key,member,at,provider,model])?;
                let n=(day*7+index as i64*3)%11+2;
                let input=2500*n;
                let cached=2100*n;
                let total=input+180*n;
                let mut usage=json!({"delta":{"inputTokens":input,"outputTokens":180*n,
                    "cachedInputTokens":cached,"totalTokens":total}});
                if provider=="claude"{
                    usage["estimatedCostUSD"]=json!(0.02*n as f64);
                    usage["delta"]["inputTokens"]=json!(input-cached);
                    if day==45 {
                        // 每百万普通输入 5 美元，上期唯一一笔折算为 1.25 美元。
                        usage["delta"]=json!({"inputTokens":250000,"cachedInputTokens":0,"outputTokens":0,"totalTokens":250000});
                    }
                }
                if index==3 {usage["billing"]=json!("subscription");}
                let data=json!({"attempt_id":key,"usage":usage});
                let record=json!({"id":key,"at":at,"kind":"usage","goal_id":"","flow_id":"flow","task_id":"sample",
                    "group_id":"core","member_id":member,"action_id":"","attempt_id":key,"cause":"","build":"test",
                    "corrects":"","post_id":"","read_of":"","data":data,"prev_hash":prev});
                let hash=db::sha(serde_json::to_vec(&record)?);
                db.execute("INSERT INTO events(id,at,kind,goal_id,flow_id,task_id,group_id,member_id,action_id,attempt_id,cause,build,data,corrects,post_id,read_of,prev_hash,hash)
                    VALUES(?1,?2,'usage','','flow','sample','core',?3,'',?1,'','test',?4,'','','',?5,?6)",
                    params![key,at,member,data.to_string(),prev,hash])?;
                prev=hash;
            }
        }
        for (id,member,short,long) in [("sample-1-0","re-1",31,57),("sample-0-1","co-1",46,23)] {
            event(db,"limits","sample",member,json!({"attempt_id":id,"limits":{
                "primary":{"windowDurationMins":300,"usedPercent":short,"resetsAt":end+3_600_000},
                "secondary":{"windowDurationMins":10080,"usedPercent":long,"resetsAt":end+3*DAY}}}))?;
        }
        Ok(())
    })
}

#[test]
fn meter_includes_previous_month_and_older_lifetime() -> Result<()> {
    let lab = Lab::new()?;
    samples(&lab.store)?;
    let meter = lab.query(json!({"kind":"meter"}))?;
    let rows = meter["hours"].as_array().unwrap();
    let earlier: Vec<_> = rows
        .iter()
        .filter(|row| row["at"].as_i64().unwrap() < now() - 35 * DAY)
        .collect();
    assert_eq!(earlier.len(), 1);
    assert_eq!(earlier[0]["usd"], 1.25);
    assert_eq!(meter["limits"].as_array().unwrap().len(), 4);
    let period = Local
        .timestamp_millis_opt(meter["as_of"].as_i64().unwrap())
        .single()
        .unwrap();
    if let Some(end) = period.checked_sub_days(Days::new(1)) {
        let noon = end.date_naive().and_hms_opt(12, 0, 0).unwrap();
        assert_eq!(meter["yesterday"].is_object(), end.naive_local() >= noon);
    }
    let subtotal: f64 = rows.iter().filter_map(|row| row["usd"].as_f64()).sum();
    assert!(meter["lifetime"].as_f64().unwrap() > subtotal);
    Ok(())
}

#[test]
#[ignore = "由桌面用量测试创建当次专用空白库"]
fn desktop_meter_fixture() -> Result<()> {
    samples(&scratch::fresh()?)
}
