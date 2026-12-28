//! 观测端只在窗口请求时读取已提交的事实。索引、摘要及标注与业务写入完全分离。
use crate::db::{Store, clean, field, id, now, one, parsed, query as rows, redact, required, sha};
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

mod abilities;
mod index;
mod meter;
mod network;
pub(crate) use meter::meter;
mod proof;
mod releases;
mod social;
mod tasks;
mod timeline;
mod weekly;

// 只有观测请求参与这把锁。订阅等待、执行调度和业务提交均不获取它。
static READER: Mutex<()> = Mutex::new(());

fn snapshot<T>(
    store: &Store,
    input: &Value,
    op: impl FnOnce(&Connection, &mut Value) -> Result<T>,
) -> Result<T> {
    let _guard = READER.lock().unwrap_or_else(|poison| poison.into_inner());
    let mut db = index::open(store)?;
    let mut target = None;
    loop {
        let tx = db.transaction()?;
        let Some(mut head) = index::advance(&tx, store, input, &mut target)? else {
            tx.commit()?;
            continue;
        };
        // 在最后一批的同一读快照里取对象内容、归属和游标。
        let result = op(&tx, &mut head)?;
        tx.commit()?;
        return Ok(result);
    }
}

pub fn query(store: &Store, input: &Value) -> Result<Value> {
    snapshot(store, input, |db, head| {
        let data = match required(input, "kind")? {
            "network" => network::read(db, input)?,
            "outputs" => releases::outputs(db, input)?,
            "mission" => {
                let goal = required(input, "goal_id")?;
                let revisions = rows(
                    db,
                    "SELECT rev,text,created_at,member_id,message_id,withdrawn FROM host.revisions
                   WHERE goal_id=? AND kind='goal' ORDER BY seq DESC",
                    [goal],
                )?;
                let current = one(
                    db,
                    "SELECT goal,goal_rev,coordinator,progress,created_at FROM host.goals WHERE id=?",
                    [goal],
                )?;
                let released=rows(db,"SELECT g.id,json_extract(e.data,'$.bytes') bytes FROM host.events e
                    JOIN host.groups g ON g.id=coalesce(json_extract(e.data,'$.group_id'),e.group_id)
                    WHERE g.goal_id=? AND e.kind='group.released' AND json_extract(e.data,'$.verified')=1
                    AND json_extract((SELECT body FROM host.approval_policy WHERE kind='monitor'),'$.details')=1",[goal])?;
                clean(json!({"revisions":revisions,"current":current,"released":released}))
            }
            "overview" => {
                let stats=one(db,"SELECT provider,model,effort,
                    json_extract((SELECT body FROM host.approval_policy WHERE kind='monitor'),'$.details') details,
                    (SELECT count(*) FROM host.sessions s JOIN host.members m ON m.id=s.member_id WHERE m.group_id='core') session_count,
                    (SELECT count(*) FROM host.problem_signals) received,
                    (SELECT count(*) FROM host.problems) clusters,
                    (SELECT count(*) FROM host.problems WHERE goal_id='e0-self') opened,
                    (SELECT count(*) FROM host.problem_signals WHERE created_at>=strftime('%s','now','localtime','start of day','utc')*1000) today,
                    (SELECT count(*) FROM timeline WHERE kind='problem.rejected') rejected FROM host.settings WHERE id=1",[])?;
                let mut result = json!({"stats":stats});
                if stats["details"] == 1 {
                    result["rejections"]=rows(db,"SELECT CASE json_extract(e.data,'$.reason')
                        WHEN 'raw_material' THEN 'raw_material' WHEN 'invalid_format' THEN 'invalid_format'
                        WHEN 'unverified' THEN 'unverified' ELSE 'unknown' END category,count(*) AS total
                        FROM timeline t JOIN host.events e ON t.id=e.id AND t.seq=e.seq
                        WHERE t.kind='problem.rejected' GROUP BY category ORDER BY total DESC,category",[])?.into();
                    result["improvement"] = crate::improve::summary(db)?;
                    result["pending"]=rows(db,"SELECT id,kind,reason,created_at FROM host.proposals WHERE kind='monitor' AND state='pending' ORDER BY rowid DESC",[])?.into();
                    result["health"]=rows(db,"SELECT h.message_id,h.response_ms,h.goal_id,h.at,j.member_id checker,
                       (SELECT group_concat(p.code) FROM host.problem_signals p WHERE p.receipt=h.receipt) anomalies
                       FROM host.health_checks h LEFT JOIN host.jobs j ON j.id=h.review ORDER BY h.at DESC LIMIT 100",[])?.into();
                }
                clean(result)
            }
            "lookup" => social::lookup(db, input)?,
            "abilities" => abilities::read(db, input)?,
            "versions" => releases::versions(db, input)?,
            "weekly" => weekly::read(db, now())?,
            "meter" => meter(db, true)?,
            "resources" => meter::resources(db, input)?,
            "group" => social::group(db, input)?,
            "edge" => social::edge(db, input)?,
            "board" => social::board(db, input)?,
            "events" => timeline::events(db, input)?,
            "tasks" => tasks::read(db, input)?,
            "detail" => {
                ensure!(db.query_row("SELECT json_extract(body,'$.details') FROM host.approval_policy WHERE kind='monitor'",[],|r|r.get::<_,bool>(0))?,"监控明细已由人类关闭");
                timeline::detail(db, input)?
            }
            "verify" => proof::verify(db, input)?,
            "notices" => json!({"notices":clean(json!(rows(db,
              "SELECT m.id message_id,m.goal_id,m.at created_at,m.kind,substr(m.text,1,180) text
               FROM host.messages m WHERE m.group_id='core' AND m.role IN ('host','core') AND
                 (m.kind IN ('failure','reminder') OR (m.kind='decision' AND EXISTS
                   (SELECT 1 FROM host.decisions d WHERE d.message_id=m.id AND d.state='pending'
                     AND d.kind IN ('proposal','question')))) ORDER BY m.seq DESC",[])?) )}),
            _ => bail!("未登记的观测查询"),
        };
        head.as_object_mut()
            .unwrap()
            .extend(data.as_object().context("观测结果应为对象")?.clone());
        Ok(head.take())
    })
}

pub fn subscribe(store: &Store, input: &Value) -> Result<Value> {
    let wait = input["wait_ms"].as_u64().unwrap_or(8000).min(12000);
    let deadline = Instant::now() + Duration::from_millis(wait);
    let mut head = snapshot(store, input, |_, head| Ok(head.take()))?;
    if head["backlog"] == 0
        && input["dataset"] == store.dataset
        && input["cursor"] == head["cursor"]
        && input["note_cursor"].as_i64().unwrap_or_default() == head["note_cursor"]
        && input.get("disconnected_since").is_none()
        && wait > 0
    {
        while Instant::now() < deadline {
            std::thread::sleep(
                deadline
                    .saturating_duration_since(Instant::now())
                    .min(Duration::from_millis(350)),
            );
            if Instant::now() >= deadline || index::changed(store, &head)? {
                head = snapshot(store, input, |_, head| Ok(head.take()))?;
                break;
            }
        }
    }
    Ok(head)
}

pub fn annotate(store: &Store, input: &Value) -> Result<Value> {
    let request = required(input, "request_id")?;
    let event = required(input, "event_id")?;
    let kind = required(input, "kind")?;
    ensure!(
        matches!(kind, "note" | "correction"),
        "标注只接受说明或更正"
    );
    let text = redact(required(input, "text")?);
    let fingerprint = sha(serde_json::to_vec(&(
        event,
        kind,
        required(input, "text")?,
    ))?);
    snapshot(store, input, |db, head| {
        ensure!(
            head["archive_available"] == true,
            "监控标注存储不可用，未写入说明"
        );
        ensure!(
            db.query_row(
                "SELECT EXISTS(SELECT 1 FROM timeline WHERE id=?)",
                [event],
                |r| r.get::<_, bool>(0)
            )?,
            "原条目不存在"
        );
        db.execute(
            "INSERT OR IGNORE INTO archive.notes(id,request_id,fingerprint,event_id,kind,text,at)
            VALUES(?,?,?,?,?,?,?)",
            params![id("N"), request, fingerprint, event, kind, text, now()],
        )?;
        one(db,"SELECT id,event_id,kind,text,at,'人类' author FROM archive.notes WHERE request_id=? AND fingerprint=?",params![request,fingerprint])
            .context("同号标注内容不一致")
    })
}

fn page_size(input: &Value) -> Result<i64> {
    let size = input["limit"].as_i64().unwrap_or(80);
    ensure!((1..=1000).contains(&size), "分页条数超出范围");
    Ok(size)
}
fn optional<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v[k].as_str().filter(|s| !s.is_empty())
}
